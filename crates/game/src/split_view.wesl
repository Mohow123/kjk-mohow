// One view of the splitscreen performance test (`split_views.rs`): a quad
// shows the image that view was drawn into, in its part of the screen.

import bevy_pbr::render::forward_io::{Vertex, VertexOutput};
import kjk::tone::encode;

// The middle of the view's part of the screen, and half its size, in clip
// space (-1 to 1, up is positive).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> place: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var image: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var image_sampler: sampler;

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let corner = vertex.position.xy;
    out.position = vec4<f32>(place.xy + corner * place.zw, 1.0, 1.0);
    // Where on the image, from its top left corner.
    out.world_position = vec4<f32>(corner.x * 0.5 + 0.5, 0.5 - corner.y * 0.5, 0.0, 1.0);
    out.world_normal = vec3<f32>(0.0, 0.0, 1.0);
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    // The image is sRGB, so it reads as linear light. The screen's texture
    // keeps stored values (`scene::encoded_view`).
    let light = textureSample(image, image_sampler, in.world_position.xy).rgb;
    return vec4<f32>(encode(light), 1.0);
}
