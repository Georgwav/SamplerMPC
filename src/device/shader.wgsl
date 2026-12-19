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
  // Nor on the hard keys: their chamfers are spanned by long thin triangles too, and the bake
  // smears down them in blotches that read as chipped edges. The shadows round them ground them.
  let capped = select(1.0, 0.0, parts[ids >> 8u].finish.x == MOULDED);
  let side = (1.0 - smoothstep(0.5, 0.85, normal.y)) * capped;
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

/// Loose grit and lint: in some cells of a grid round the device, one small speck. Returns how
/// much of this point it covers, and whether it is pale lint (1) or dark grit (0).
fn specks(p: vec3f, footprint: f32) -> vec2f {
  let cell = floor(p / SPECK_CELL);
  let seed = hash3(cell + 31.0);
  if (seed.x > SPECK_SHARE) { return vec2f(0.0); }
  let size = SPECK_SIZE * (0.25 + 0.75 * seed.y * seed.y);
  let centre = (cell + 0.2 + 0.6 * hash3(cell + 77.0)) * SPECK_CELL;
  let away = length(p - centre);
  // Smaller than a pixel, a speck fades rather than flickers.
  let cover = (1.0 - smoothstep(size * 0.5, size + footprint, away)) * min(1.0, size / footprint);
  // Some grit sits proud and dark, most is a faint grey fleck.
  return vec2f(cover * (0.3 + 0.55 * fract(seed.y * 13.0)), step(0.6, seed.z));
}

/// Oily fingerprints on the device's top, seen from above: how much of one lies on this point,
/// ridges and all, where the finger pressed hard enough to leave them.
fn prints(p: vec2f, footprint: f32) -> f32 {
  let cell = floor(p / PRINT_CELL);
  let seed = hash3(vec3f(cell, 5.0));
  if (seed.x > PRINT_SHARE) { return 0.0; }
  let centre = (cell + 0.3 + 0.4 * hash3(vec3f(cell, 9.0)).xy) * PRINT_CELL;
  let angle = seed.y * 2.0 * PI;
  let along = vec2f(cos(angle), sin(angle));
  let offset = p - centre;
  // A finger's pad: an oval about 13 by 17 mm.
  let q = vec2f(dot(offset, along), dot(offset, vec2f(-along.y, along.x))) / vec2f(0.0065, 0.0085);
  let r = length(q);
  let shape = 1.0 - smoothstep(0.55, 1.0, r);
  if (shape <= 0.0) { return 0.0; }
  // Loops round a core a little off the middle, bent unevenly; they blur to an even film
  // before they get finer than a pixel.
  let bent = length(q - vec2f(0.0, 0.2)) + (noise(q * 2.5 + seed.z * 40.0) - 0.5) * 0.35;
  let ridges = 0.5 + 0.5 * sin(bent * 0.0075 / PRINT_RIDGE * 2.0 * PI);
  let sharp = clamp(PRINT_RIDGE / (footprint * 3.0), 0.0, 1.0);
  let pressed = smoothstep(0.2, 0.65, noise(q * 1.2 + seed.z * 17.0));
  return shape * mix(0.55, ridges, sharp) * (0.35 + 0.65 * pressed) * (0.5 + 0.5 * seed.z);
}

/// Fine hairline scratches, seen from above: straight, tapering at both ends, a few to each
/// cell of a grid; how strongly one crosses this point.
fn scratches(p: vec2f, footprint: f32) -> f32 {
  let cell = floor(p / SCRATCH_CELL);
  var most = 0.0;
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let c = cell + vec2f(f32(x), f32(y));
      let seed = hash3(vec3f(c, 13.0));
      if (seed.x > SCRATCH_SHARE) { continue; }
      let middle = (c + hash3(vec3f(c, 17.0)).xy) * SCRATCH_CELL;
      // Most scratches run one way, as the device slides in and out of a bag.
      let angle = (seed.y - 0.5) * select(1.2, PI, fract(seed.z * 11.0) > 0.5);
      let dir = vec2f(cos(angle), sin(angle));
      let reach = SCRATCH_CELL * (0.2 + 0.7 * seed.z);
      let at = clamp(dot(p - middle, dir), -reach, reach);
      let away = length(p - middle - dir * at);
      let width = SCRATCH_WIDTH * (1.0 - pow(at / reach, 2.0)) * (0.5 + seed.z);
      let line = (1.0 - smoothstep(0.0, max(width, footprint), away)) * min(1.0, width * 2.0 / footprint);
      most = max(most, line * (0.35 + 0.65 * fract(seed.z * 7.0)));
    }
  }
  return most;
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
  if (parts[in.ids >> 8u].finish.x == MOULDED) {
    // A hard cap's top, chamfer and walls are flat facets. Smoothed across a chamfer's long thin
    // triangles, the normal tilts in blotches that read as chips, so the tilt is taken from the
    // facet itself; which way it faces round the cap stays smooth, so round corners stay round.
    var facet = normalize(cross(dpdx(in.world), dpdy(in.world)));
    facet *= sign(dot(facet, normal));
    let up = normalize(parts[in.ids >> 8u].world[1].xyz);
    let around = normal - up * dot(normal, up);
    let tilt = dot(facet, up);
    if (dot(around, around) > 1e-6) {
      normal = normalize(normalize(around) * sqrt(max(1.0 - tilt * tilt, 0.0)) + up * tilt);
    } else {
      normal = facet;
    }
  }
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
    // Dust and fine scratches on the glass catch the room's light even where it doesn't mirror.
    let on_device = (scene.device * vec4f(in.world, 1.0)).xyz;
    let size = max(length(fwidth(in.world)), 1e-7);
    let dust = specks(on_device, size).x * GLASS_DUST;
    let scratch = scratches(on_device.xz * 1.37 + 0.11, size) * GLASS_SCRATCH;
    let haze = mirror + studio(in.world, normal, 0.8) * (dust * 0.35 + scratch * 0.12)
      + studio(in.world, reflect(-view, normal), 0.05) * scratch * 0.25;
    let panel = screen.rgb * 1.15 * (1.0 - fresnel) * (1.0 - dust * 0.5);
    // Lit pixels shine through the glass a little, as a backlit panel does.
    let lit = max(panel.r, max(panel.g, panel.b));
    let light = panel + haze;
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
    } else {
      // Keys and knobs: the spot the finger lands on is polished and a little grubby.
      let worn = exp(-pow(length(in.local.xz - part.finish.zw) / KEY_RADIUS, 2.0))
        * (0.6 + 0.8 * noise3(in.local / 0.003).z);
      rough = clamp(rough - worn * KEY_POLISH, 0.05, 1.0);
      color *= 1.0 - worn * KEY_DARKEN;
    }
    // No two caps aged alike: each has yellowed and greyed a little in its own way.
    let batch = hash3(vec3f(f32(in.ids >> 8u), 3.0, 7.0));
    color *= (1.0 + (batch.y - 0.5) * 0.04 * AGE) * (1.0 - AGE * batch.x * vec3f(0.0, 0.03, 0.09));
    rough = clamp(rough + (batch.z - 0.5) * 0.08 * AGE, 0.05, 1.0);
  }
  if (finish != LENS && material.kind != 2.0) {
    // A device that has been played. All of it in the device's own frame, so it travels with it.
    let on_device = (scene.device * vec4f(in.world, 1.0)).xyz;
    let up = (scene.device * vec4f(normal, 0.0)).y;
    let anodised = metal > 0.5 && material.grain > 0.0;
    let bright = dot(color, vec3f(0.3, 0.6, 0.1));
    // Rubbed edges: where the surface turns sharply the anodising has worn to bare metal.
    if (anodised) {
      let bend = length(fwidth(normalize(in.normal))) / footprint;
      // Only along the crest, half way round the bend, where things actually rub it.
      let crest = exp(-pow((abs(up) - 0.7) / 0.18, 2.0));
      let edge = smoothstep(150.0, 600.0, bend) * crest * smoothstep(0.35, 0.65, noise3(on_device / 0.004).y);
      color = mix(color, EDGE_COLOR, edge * EDGE_WEAR);
      rough = mix(rough, 0.22, edge * EDGE_WEAR);
    }
    // Marks lie flat on whichever face they are on: the top, or a wall seen from the side.
    let turned = (scene.device * vec4f(normal, 0.0)).xyz;
    let wall = select(on_device.zy, on_device.xy, abs(turned.z) > abs(turned.x));
    let face = select(wall + 0.37, on_device.xz, up > 0.6);
    // Hairline scratches catch the light in the aluminium; on the caps they are faint scuffs.
    if ((anodised && abs(up) < 0.4 || up > 0.6) && (anodised || finish == MOULDED)) {
      // The walls only get short, faint scuffs from the bag and the desk.
      let on_top = up > 0.6;
      let scratch = scratches(face * select(2.5, 1.0, on_top), footprint * select(2.5, 1.0, on_top))
        * SCRATCH * select(0.35, 1.0, anodised) * select(0.45, 1.0, on_top);
      color = mix(color, select(color * 0.92, EDGE_COLOR, anodised), scratch);
      rough = mix(rough, select(0.75, 0.12, anodised), scratch);
    }
    // Fingerprints: skin oil makes the satin aluminium and the caps glossier and darker.
    if ((anodised && abs(up) < 0.4 || up > 0.6) && (anodised || finish == MOULDED || finish == SILICONE)) {
      let print = prints(face, footprint) * PRINT;
      rough = mix(rough, rough * 0.45, print);
      color *= 1.0 - print * 0.14;
    }
    // The tops of the caps are grubby in faint patches where hands rest and slide.
    if (up > 0.6 && (finish == MOULDED || finish == SILICONE)) {
      let grubby = smoothstep(0.45, 0.95, noise3(on_device / 0.007).y) * GRIME * 0.09;
      color = mix(color, GRIME_COLOR, grubby);
    }
    // Grease and dirt packed down in the wells round the caps. Not on the caps themselves:
    // blotches down their sides read as chipped edges.
    let shut = 1.0 - in.open;
    let capped = finish == MOULDED || finish == SILICONE;
    let grime = GRIME * smoothstep(0.02, 0.4, shut) * (0.4 + 0.9 * noise3(on_device / 0.0025).x) * select(1.0, 0.0, capped);
    color = mix(color, GRIME_COLOR * select(1.0, 0.35, bright < 0.1), clamp(grime, 0.0, 1.0) * 0.55);
    rough = mix(rough, 0.8, grime * 0.5);
    // Fine dust in drifts: most on what faces up, plain to see on dark surfaces.
    let drift = smoothstep(0.35, 0.85, noise3(on_device / DUST_SIZE).x) * (0.6 + 0.4 * noise3(on_device / 0.0015).z);
    let dust = DUST * drift * (0.25 + 0.75 * max(up, 0.0)) * (1.0 - 0.75 * smoothstep(0.1, 0.6, bright));
    // On the aluminium it only dulls the sheen a little; big blotches would read as stains.
    let settled = dust * select(1.0, 0.3, anodised);
    color = mix(color, DUST_COLOR, settled * mix(0.75, 0.4, smoothstep(0.05, 0.3, bright)));
    rough = mix(rough, 0.9, settled * 0.6);
    metal *= 1.0 - settled * 0.4;
    // Grit and lint; silicone pads gather twice as much.
    var speck = specks(on_device, footprint);
    if (finish == SILICONE) {
      let more = specks(on_device + SPECK_CELL * 0.5, footprint);
      if (more.x > speck.x) { speck = more; }
    }
    color = mix(color, select(GRIME_COLOR * 0.25, DUST_COLOR * 1.4, speck.y > 0.5), speck.x);
    rough = mix(rough, 0.9, speck.x);
    metal *= 1.0 - speck.x;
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
