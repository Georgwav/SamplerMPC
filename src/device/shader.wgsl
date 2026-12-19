const PI = 3.14159265359;

struct Softbox { centre: vec4f, right: vec4f, up: vec4f }
struct Scene {
  view: mat4x4f,
  light: mat4x4f,
  eye: vec4f,
  sun: vec4f,            // direction to the key light, strength
  device: mat4x4f,       // world to the resting device, for its shade on the table
  half_size: vec4f,      // half the device's size, how soft its shadow is
  boxes: array<Softbox, 4>,
  soft: array<vec4f, 3>, // the lamps' light on a matt surface, by direction
}
struct Part { world: mat4x4f, glow: vec4f, ring: vec4f, lamp: vec4f, finish: vec4f }
const SILICONE = 1.0;
const MOULDED = 2.0;
const LENS = 3.0;
struct Material { color: vec3f, roughness: f32, metal: f32, coat: f32, grain: f32, kind: f32 }

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var<storage, read> parts: array<Part>;
@group(0) @binding(2) var<storage, read> materials: array<Material>;
@group(0) @binding(3) var smooth_sampler: sampler;
@group(0) @binding(4) var screen_image: texture_2d<f32>;
@group(0) @binding(5) var signature_image: texture_2d<f32>;
@group(0) @binding(6) var table_image: texture_2d<f32>;
@group(0) @binding(7) var table_sampler: sampler;
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;

struct Surface {
  @builtin(position) clip: vec4f,
  @location(0) world: vec3f,
  @location(1) normal: vec3f,
  @location(2) uv: vec2f,
  @location(3) local: vec3f,
  @location(4) @interpolate(flat) ids: u32,
  /// How open the studio is to this point: 1 out in the open, less down in gaps and wells.
  @location(5) open: f32,
}

@vertex fn device_vertex(@location(0) position: vec3f, @location(1) normal: vec3f, @location(2) uv: vec2f,
                         @location(3) occlusion: f32, @builtin(instance_index) ids: u32) -> Surface {
  let world = parts[ids >> 8u].world * vec4f(position, 1.0);
  let turned = (parts[ids >> 8u].world * vec4f(normal, 0.0)).xyz;
  // Only on faces that do not look up: flat tops are spanned by long triangles, which would smear
  // the bake, while sides and walls go down into the gaps where the shade belongs.
  let side = 1.0 - smoothstep(0.5, 0.85, normal.y);
  return Surface(scene.view * world, world.xyz, turned, uv, position, ids, mix(1.0, occlusion, OCCLUSION * side));
}

@vertex fn shadow_vertex(@location(0) position: vec3f, @builtin(instance_index) ids: u32) -> @builtin(position) vec4f {
  return scene.light * parts[ids >> 8u].world * vec4f(position, 1.0);
}

@vertex fn table_vertex(@builtin(vertex_index) index: u32) -> Surface {
  let corner = vec2f(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
  let world = vec3f(corner.x * 4.0, 0.0, -corner.y * 4.0);
  return Surface(scene.view * vec4f(world, 1.0), world, vec3f(0.0, 1.0, 0.0), world.xz, world, 0u, 1.0);
}

fn hash3(p: vec3f) -> vec3f {
  var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
  q += dot(q, q.yxz + 33.33);
  return fract((q.xxy + q.yxx) * q.zyx);
}

fn noise(p: vec2f) -> f32 {
  let cell = floor(p);
  let f = fract(p);
  let s = f * f * (3.0 - 2.0 * f);
  let a = hash3(vec3f(cell, 1.0)).x;
  let b = hash3(vec3f(cell + vec2f(1.0, 0.0), 1.0)).x;
  let c = hash3(vec3f(cell + vec2f(0.0, 1.0), 1.0)).x;
  let d = hash3(vec3f(cell + vec2f(1.0, 1.0), 1.0)).x;
  return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

/// Smooth noise in space, the same from every side: three values, each 0 to 1.
fn noise3(p: vec3f) -> vec3f {
  let cell = floor(p);
  let f = fract(p);
  let s = f * f * (3.0 - 2.0 * f);
  var sum = vec3f(0.0);
  for (var corner = 0u; corner < 8u; corner++) {
    let step = vec3f(f32(corner & 1u), f32((corner >> 1u) & 1u), f32(corner >> 2u));
    let weight = mix(1.0 - s, s, step);
    sum += hash3(cell + step + 200.0) * weight.x * weight.y * weight.z;
  }
  return sum;
}

fn fbm(start: vec2f) -> f32 {
  var p = start;
  var sum = 0.0;
  var weight = 0.5;
  for (var octave = 0; octave < 5; octave++) {
    sum += noise(p) * weight;
    p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p;
    weight *= 0.5;
  }
  return sum;
}

/// The share of a bell curve `spread` wide, centred `at`, that falls within `half` of zero.
fn covered(at: f32, half: f32, spread: f32) -> f32 {
  let k = 1.2 / max(spread, 1e-4);
  // Kept in range: the GPU's tanh overflows far from zero.
  return 0.5 * (tanh(clamp((at + half) * k, -9.0, 9.0)) - tanh(clamp((at - half) * k, -9.0, 9.0)));
}

const ROOM = vec3f(ROOM_TONE, ROOM_TONE * 1.005, ROOM_TONE * 1.028);
const FLOOR = vec3f(0.87, 0.86, 0.83);
const FILL = vec3f(0.36, 0.362, 0.37);

/// The studio as seen along a ray, blurred by how rough the surface is.
fn studio(origin: vec3f, ray: vec3f, blur: f32) -> vec3f {
  var light = mix(ROOM, FLOOR, smoothstep(0.12 + blur, -0.12 - blur, ray.y + 0.1));
  for (var index = 0; index < 4; index++) {
    let panel = scene.boxes[index];
    let facing = normalize(cross(panel.right.xyz, panel.up.xyz));
    let reach = dot(panel.centre.xyz - origin, facing) / min(dot(ray, facing), -1e-3);
    if (dot(ray, facing) > -1e-3 || reach < 0.0) { continue; }
    let hit = origin + ray * reach - panel.centre.xyz;
    let spread = reach * blur;
    light += panel.centre.w * covered(dot(hit, panel.right.xyz), panel.right.w, spread)
                            * covered(dot(hit, panel.up.xyz), panel.up.w, spread);
  }
  return light;
}

/// The studio's light falling on a matt surface.
fn ambient(n: vec3f) -> vec3f {
  let lamps = dot(scene.soft[0], vec4f(1.0, n)) + dot(scene.soft[1], vec4f(n.x * n.y, n.y * n.z, 3.0 * n.z * n.z - 1.0, n.x * n.z))
    + scene.soft[2].x * (n.x * n.x - n.y * n.y);
  // The walls' light, kept brighter than they look in a reflection: they bounce the lamps.
  return mix(FILL, FLOOR, 0.5 - 0.5 * n.y) + max(lamps, 0.0);
}

fn sunlight(world: vec3f, normal: vec3f, pixel: vec2f) -> f32 {
  let at = scene.light * vec4f(world + normal * 0.0005, 1.0);
  let uv = at.xy * vec2f(0.5, -0.5) + 0.5;
  if (any(abs(at.xy) > vec2f(0.99))) { return 1.0; }
  let turn = (fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715)))) + scene.eye.w * 0.618034) * 2.0 * PI;
  var lit = 0.0;
  for (var index = 0; index < 12; index++) {
    let angle = f32(index) * 2.39996323 + turn;
    let offset = vec2f(cos(angle), sin(angle)) * sqrt((f32(index) + 0.5) / 12.0) * scene.half_size.w;
    lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, at.z - 0.0004);
  }
  return lit / 12.0;
}

/// `through` is how much light the surface lets in and scatters: shade under it and down in its
/// gaps is lifted and softened, as in silicone or thin plastic.
fn shade(world: vec3f, normal: vec3f, color: vec3f, metal: f32, rough: f32, coat: f32, shut: f32, through: f32, pixel: vec2f) -> vec3f {
  let open = mix(shut, 1.0, through * 0.5);
  let view = normalize(scene.eye.xyz - world);
  let facing = clamp(dot(normal, view), 0.02, 1.0);
  let alpha = rough * rough;
  let mirror = reflect(-view, normal);
  let f0 = mix(vec3f(0.04), color, metal);
  // Split-sum fit (Karis): how much a rough surface reflects at this angle.
  let r = rough * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
  let a004 = min(r.x * r.x, exp2(-9.28 * facing)) * r.x + r.y;
  let scale = vec2f(-1.04, 1.04) * a004 + r.zw;
  var result = studio(world, mirror, alpha * 1.9) * (f0 * scale.x + scale.y) * open;
  result += color * (1.0 - metal) * ambient(normal) * 0.96 * open;
  let sun = scene.sun.xyz;
  // Light that went in elsewhere comes back out softly, past where the key light stops.
  let wrapped = clamp((dot(normal, sun) + 0.5) / 1.5, 0.0, 1.0) - max(dot(normal, sun), 0.0);
  result += color * color * through * 0.35 * scene.sun.w * wrapped / PI;
  let incoming = max(dot(normal, sun), 0.0);
  if (incoming > 0.0) {
    let h = normalize(sun + view);
    let nh = max(dot(normal, h), 0.0);
    let a2 = alpha * alpha;
    let d = a2 / (PI * pow(nh * nh * (a2 - 1.0) + 1.0, 2.0));
    let k = alpha * 0.5;
    let v = 0.25 / ((facing * (1.0 - k) + k) * (incoming * (1.0 - k) + k));
    let fresnel = f0 + (1.0 - f0) * pow(1.0 - clamp(dot(h, view), 0.0, 1.0), 5.0);
    let strength = scene.sun.w * incoming * sunlight(world, normal, pixel);
    result += (color * (1.0 - metal) / PI + fresnel * d * v) * strength;
  }
  if (coat > 0.0) {
    let sheen = coat * (0.04 + 0.96 * pow(1.0 - facing, 5.0));
    result = result * (1.0 - sheen) + studio(world, mirror, 0.005) * sheen;
  }
  return result;
}

@fragment fn device_fragment(in: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4f {
  let part = parts[in.ids >> 8u];
  let material = materials[in.ids & 255u];
  let screen = textureSample(screen_image, smooth_sampler, in.uv);
  let cut = textureSample(signature_image, smooth_sampler, in.uv).a;
  let texel = max(3.0 / vec2f(textureDimensions(signature_image)), fwidth(in.uv) * 0.6);
  let slope = vec2f(
    textureSample(signature_image, smooth_sampler, in.uv + vec2f(texel.x, 0.0)).a - textureSample(signature_image, smooth_sampler, in.uv - vec2f(texel.x, 0.0)).a,
    textureSample(signature_image, smooth_sampler, in.uv + vec2f(0.0, texel.y)).a - textureSample(signature_image, smooth_sampler, in.uv - vec2f(0.0, texel.y)).a);
  var normal = normalize(in.normal) * select(-1.0, 1.0, front);
  var rough = material.roughness;
  var color = material.color;
  var metal = material.metal;
  if (material.kind == 1.0) {
    // A black panel under coated glass: the glass only shows the studio where it catches it,
    // most at a glancing angle, sharp enough that the lamps read as streaks.
    let view = normalize(scene.eye.xyz - in.world);
    let facing = clamp(dot(normal, view), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - facing, 5.0);
    // Glass that gets touched is never quite clean: faint oily patches, thickest low on the screen
    // where fingers land, blur its reflection and scatter a little haze even face on.
    let smear = smoothstep(0.52, 0.78, fbm(in.uv * vec2f(9.0, 5.0) + 3.7)) * mix(0.45, 1.0, in.uv.y) * SMUDGE;
    let mirror = studio(in.world, reflect(-view, normal), mix(0.004, SMUDGE_BLUR, smear)) * fresnel * SCREEN_GLASS
      + studio(in.world, normal, 0.8) * smear * SMUDGE_HAZE;
    let panel = screen.rgb * 1.15 * (1.0 - fresnel);
    // Lit pixels shine through the glass a little, as a backlit panel does.
    let lit = max(panel.r, max(panel.g, panel.b));
    let light = panel + mirror;
    return vec4f(light, clamp(lit * SCREEN_GLOW / max(max(light.r, max(light.g, light.b)), 1e-4), 0.0, 1.0));
  }
  if (material.kind == 2.0) {
    if (cut < 0.02) { discard; }
    normal = normalize(normal + (part.world * vec4f(slope.x, 0.0, slope.y, 0.0)).xyz * 0.7);
    color = ENGRAVE_COLOR;
    metal = 1.0;
    rough = ENGRAVE_ROUGHNESS;
  }
  if (material.grain > 0.0) {
    // The grain fades out before it gets finer than a pixel, so it never shimmers.
    let fine = clamp(GRAIN_SIZE * 2.4 / max(length(fwidth(in.local)), 1e-7), 0.0, 1.0);
    let grain = hash3(floor(in.local / GRAIN_SIZE) + 400.0) - 0.5;
    normal = normalize(normal + grain * GRAIN_STRENGTH * fine);
    rough = clamp(rough + grain.x * GRAIN_JITTER * fine, 0.05, 1.0);
  }
  let finish = part.finish.x;
  var coat = material.coat;
  var through = 0.0;
  // Where on an LED's lens this is: 0 at its centre, 1 at its rim; and how far outside it, m.
  let from_lamp = in.local.xz - part.lamp.xy;
  let lens = length(from_lamp / max(part.lamp.zw, vec2f(1e-5)));
  let outside = length(max(abs(from_lamp) - part.lamp.zw, vec2f(0.0)));
  let footprint = max(length(fwidth(in.local)), 1e-7);
  if (finish == LENS) {
    // Smoked glossy plastic over the die, faintly its colour even when off.
    color = LENS_COLOR + part.glow.rgb * LENS_TINT;
    metal = 0.0;
    rough = LENS_ROUGHNESS;
    coat = 0.5;
  } else if ((finish == SILICONE || finish == MOULDED) && metal < 0.5) {
    // A fine moulded texture, fading out before it gets finer than a pixel; and a satin sheen
    // that drifts a little across the cap, as real plastic does.
    let fine = clamp(PLASTIC_SIZE * 2.0 / footprint, 0.0, 1.0);
    let bump = (noise3(in.local / PLASTIC_SIZE) - 0.5) * 2.0;
    // Silicone is cast smoother than the hard caps are moulded.
    normal = normalize(normal + bump * PLASTIC_STRENGTH * fine * select(1.0, 0.6, finish == SILICONE));
    let drift = noise3(in.local / 0.003).x - 0.5;
    rough = clamp(rough + bump.x * PLASTIC_JITTER * fine + drift * PLASTIC_SATIN * 2.0, 0.05, 1.0);
    through = select(CAP_TRANSLUCENCY, PAD_TRANSLUCENCY, finish == SILICONE);
    if (finish == SILICONE) {
      // Years of fingers polish the middle of a pad a little smoother and darker, unevenly.
      let worn = exp(-pow(length(in.local.xz - part.finish.zw) / WEAR_RADIUS, 2.0))
        * (0.7 + 0.6 * noise3(in.local / 0.004).y);
      rough = clamp(rough - worn * WEAR_POLISH, 0.05, 1.0);
      color *= 1.0 - worn * WEAR_DARKEN;
    }
  }
  var light = shade(in.world, normal, color, metal, rough, coat, in.open, through, in.clip.xy);
  if (finish == SILICONE && metal < 0.5) {
    // Silicone's velvet: a soft glow of the studio along its edges.
    let view = normalize(scene.eye.xyz - in.world);
    let grazing = pow(1.0 - clamp(dot(normal, view), 0.0, 1.0), 3.0);
    light += color * studio(in.world, reflect(-view, normal), 0.6) * grazing * PAD_SHEEN * in.open;
  }
  var glow = part.glow.rgb * part.glow.a;
  if (finish == LENS) {
    // The die is a hot point under the lens: brightest in the middle, dimmer to the rim.
    glow *= mix(LENS_EDGE, LENS_CORE, exp(-lens * lens * 3.0));
  } else if (finish != 0.0 && part.lamp.z > 0.0) {
    // The cap round a lit LED: its light carried a little way into the plastic.
    let spill = glow * SPILL * exp(-outside / SPILL_REACH) * smoothstep(0.0, 0.0002, outside);
    light += spill * color * (0.6 + through);
    glow = vec3f(0.0);
    let hit = part.finish.y;
    if (hit > 0.0 && finish == SILICONE) {
      // Struck, the LED's flash scatters through the whole silicone: strongest near the LED,
      // a wash across the rest, and brighter at the rim, where the silicone thins down the sides.
      let up = abs((scene.device * vec4f(normal, 0.0)).y);
      let rim = 1.0 - smoothstep(0.35, 0.9, up);
      let carried = exp(-outside / HIT_REACH) + HIT_WASH + rim * HIT_EDGE;
      glow = part.glow.rgb * hit * carried * (0.5 + through);
    }
  }
  if (part.ring.w > 0.0) {
    let away = in.local.xz - part.ring.xy;
    let turned = fract((atan2(away.x, -away.y) + part.ring.w * 0.5) / (2.0 * PI)) * 2.0 * PI;
    let end = part.ring.z * part.ring.w;
    // Light past the lit end fades over a short way through the frosted guide.
    let lit = 1.0 - smoothstep(end - 0.015, end + 0.05, turned);
    let leak = RING_LEAK * exp(-max(turned - end, 0.0) / 0.35) * select(0.0, 1.0, part.ring.z > 0.0);
    // Each LED under it a soft hot spot, the guide brightest along its middle.
    let spots = 1.0 + RING_RIPPLE * cos(turned * RING_HOTSPOTS);
    let across = length(away) / max(part.lamp.z, 1e-4);
    let middle = 0.7 + 0.5 * exp(-pow((across - 0.88) / 0.08, 2.0));
    glow *= max(lit * spots * middle, leak);
  }
  if (material.kind == 2.0) { return vec4f(light, cut); }
  // Alpha carries how much of the light shines out, for the bloom.
  let shine = max(glow.r, max(glow.g, glow.b));
  light = light * (1.0 - min(shine, 0.85)) + glow;
  return vec4f(light, min(shine / max(max(light.r, max(light.g, light.b)), 1e-4), 1.0));
}

/// Small round pits, a few of the grid's cells holding one.
fn pits(p: vec2f, share: f32) -> f32 {
  let seed = hash3(vec3f(floor(p), 7.0));
  if (seed.z > share) { return 0.0; }
  let size = 0.10 + 0.18 * seed.z / share;
  return 1.0 - smoothstep(size * 0.5, size, length((fract(p) - 0.3 - 0.4 * seed.xy) * vec2f(1.0, 0.7 + seed.x * 0.6)));
}


/// Poured concrete, painted once: soft clouds, trowel mottling, sand and fine pits.
@fragment fn table_paint(@builtin(position) at: vec4f) -> @location(0) vec4f {
  let p = at.xy / 4096.0 * TILE;
  let warp = vec2f(noise(p * 11.0), noise(p * 11.0 + 40.0));
  let clouds = fbm(p * 8.0 + warp * 0.8) - 0.5;
  let mottle = fbm(p * 38.0 + warp * 5.0) - 0.5;
  let ridges = abs(fbm(p * vec2f(70.0, 110.0) + mottle * 4.0) - 0.47);
  let sand = noise(p * 1900.0) + noise(p * 900.0) - 1.0;
  let rough = vec2f(noise(p * 900.0), noise(p * 900.0 + 70.0)) * 0.35;
  let patches = smoothstep(0.4, 0.7, noise(p * 24.0));
  let holes = pits(p * 420.0 + rough, 0.05) * patches + pits(p * 150.0 + rough, 0.012) * 0.8;
  return vec4f(TABLE_TONE + clouds * TABLE_CLOUDS + mottle * TABLE_MOTTLE - smoothstep(0.03, 0.0, ridges) * 0.03 + sand * 0.035 - holes * 0.15);
}

@vertex fn paint_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
  return vec4f(vec2f(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn table_fragment(in: Surface) -> @location(0) vec4f {
  let tone = textureSample(table_image, table_sampler, in.world.xz / TILE + 0.5).r;
  let color = vec3f(1.0, 0.992, 0.968) * tone;
  // The device hides part of the studio from the table round it.
  let local = (scene.device * vec4f(in.world, 1.0)).xyz;
  let outside = length(max(abs(local) - scene.half_size.xyz, vec3f(0.0)));
  let open = 1.0 - 0.6 * exp(-outside / 0.007) - 0.14 * exp(-outside / 0.05);
  // The lamps make a pool of light round the device; the table falls off into the room past it.
  let reach = length(local.xz) / POOL_SIZE;
  let pool = mix(POOL_EDGE, 1.0, exp(-reach * reach));
  return vec4f(pool * shade(in.world, vec3f(0.0, 1.0, 0.0), color, 0.0, TABLE_ROUGHNESS, 0.0, open, 0.0, in.clip.xy), 0.0);
}
