@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var glow: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;

struct Page { @builtin(position) clip: vec4f, @location(0) uv: vec2f }

@vertex fn page(@builtin(vertex_index) index: u32) -> Page {
  let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
  return Page(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

/// Only the light that shines out, at half the size.
@fragment fn shining(in: Page) -> @location(0) vec4f {
  let texel = 1.0 / vec2f(textureDimensions(image));
  var sum = vec4f(0.0);
  for (var corner = 0u; corner < 4u; corner++) {
    let side = vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    let light = textureSample(image, smooth_sampler, in.uv + side * texel * 0.75);
    sum += vec4f(light.rgb * light.a, 1.0);
  }
  return sum / 4.0;
}

/// Halves an image with a wide, stable filter.
@fragment fn shrink(in: Page) -> @location(0) vec4f {
  let texel = 1.0 / vec2f(textureDimensions(image));
  var sum = textureSample(image, smooth_sampler, in.uv) * 4.0;
  for (var corner = 0u; corner < 4u; corner++) {
    let side = vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    sum += textureSample(image, smooth_sampler, in.uv + side * texel);
  }
  return sum / 8.0;
}

@fragment fn grow(in: Page) -> @location(0) vec4f {
  let texel = 1.0 / vec2f(textureDimensions(image));
  var sum = vec4f(0.0);
  for (var x = -1; x <= 1; x++) {
    for (var y = -1; y <= 1; y++) {
      sum += textureSample(image, smooth_sampler, in.uv + vec2f(f32(x), f32(y)) * texel) * f32((2 - abs(x)) * (2 - abs(y)));
    }
  }
  return sum / 16.0 * 0.8;
}

/// Khronos neutral: keeps product colours true and only rolls off the brightest light.
fn tone(light: vec3f) -> vec3f {
  let low = min(light.r, min(light.g, light.b));
  var color = light - select(0.04, low - 6.25 * low * low, low < 0.08);
  let peak = max(color.r, max(color.g, color.b));
  if (peak < 0.76) { return color; }
  let rolled = 1.0 - 0.0576 / (peak - 0.52);
  color *= rolled / peak;
  return mix(color, vec3f(rolled), 1.0 - 1.0 / (0.15 * (peak - rolled) + 1.0));
}

@fragment fn finish(in: Page) -> @location(0) vec4f {
  let light = textureSample(image, smooth_sampler, in.uv).rgb + textureSample(glow, smooth_sampler, in.uv).rgb * 0.22;
  // A breath of noise, so soft gradients never show bands.
  let grain = fract(52.9829189 * fract(dot(in.clip.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
  let toned = clamp(tone(light * EXPOSURE), vec3f(0.0), vec3f(1.0));
  // A gentle S-curve, like a print: deeper shadows, brighter highlights, the middle kept.
  let curved = mix(toned, toned * toned * (3.0 - 2.0 * toned), CONTRAST);
  return vec4f(curved + grain / 400.0, 1.0);
}

/// The newest picture, weighed into the average by the blend.
@fragment fn keep(in: Page) -> @location(0) vec4f {
  return textureLoad(image, vec2i(in.clip.xy), 0);
}

/// The full-window screen, pixel for pixel.
@fragment fn panel(in: Page) -> @location(0) vec4f {
  return vec4f(textureLoad(image, vec2i(in.clip.xy), 0).rgb, 1.0);
}
