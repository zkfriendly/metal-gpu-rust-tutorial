# Drawing a Triangle with Metal in Rust

Render a colorful 2D triangle by sending draw commands to the GPU from Rust with `objc2-metal` and `objc2-metal-kit`.

This tutorial follows the same rendering path as Apple's "Drawing a triangle with Metal 4" sample: create a renderer, create long-lived Metal objects, create a render pipeline, encode one render pass each frame, draw three vertices, and present the drawable. The Rust code uses the `objc2` bindings to call Apple's Objective-C frameworks directly, so every important object still has the same Metal name: `MTLDevice`, `MTKView`, `MTLCommandQueue`, `MTLRenderPipelineState`, `MTLRenderCommandEncoder`, and `CAMetalDrawable`.

## Start a Rust Metal Project

Create a new binary crate:

```sh
cargo new metal
cd metal
```

This tutorial targets macOS because it creates an AppKit window and renders into a MetalKit view. The project needs `objc2` plus the framework crates for Foundation, AppKit, Metal, MetalKit, CoreGraphics, and QuartzCore.

Replace your `Cargo.toml` with:

```toml
[package]
name = "metal"
version = "0.1.0"
edition = "2024"

[dependencies]
objc2 = "0.6"
objc2-app-kit = { version = "0.3.2", features = ["NSApplication", "NSWindow", "NSView", "NSRunningApplication", "NSEvent", "NSResponder"] }
objc2-core-graphics = { version = "0.3.2", features = ["CGGeometry"] }
objc2-foundation = { version = "0.3", features = ["NSError", "NSGeometry", "NSNotification", "NSObject", "NSString"] }
objc2-metal = { version = "0.3", features = [
    "MTLAllocation", "MTLBuffer", "MTLCommandBuffer", "MTLCommandEncoder",
    "MTLCommandQueue", "MTLDevice", "MTLDrawable", "MTLLibrary",
    "MTLPixelFormat", "MTLRenderCommandEncoder", "MTLRenderPass",
    "MTLRenderPipeline", "MTLResource", "MTLTexture", "MTLTypes",
] }
objc2-metal-kit = { version = "0.3.2", features = ["MTKView"] }
objc2-quartz-core = { version = "0.3.2", features = ["CAMetalLayer"] }
```

Then put the triangle app in `src/main.rs`. The rest of this tutorial explains the pieces of that file in the order they matter:

```text
metal/
├── Cargo.toml
└── src/
    └── main.rs
```

Before running, confirm Rust can compile the framework bindings:

```sh
cargo check
```

## Create a Renderer

An AppKit app needs an object that owns the window and an object that draws into the `MTKView`. In Objective-C, Apple uses `MetalKitViewDelegate` plus renderer classes. In Rust, we create Objective-C classes with `objc2::define_class!`.

The app delegate creates the window, the Metal device, the `MTKView`, and the renderer:

```rust
let device = MTLCreateSystemDefaultDevice().expect("this Mac does not support Metal");
let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(640.0, 480.0));

let view = MTKView::initWithFrame_device(MTKView::alloc(mtm), frame, Some(&device));
view.setPreferredFramesPerSecond(60);
view.setPaused(false);
view.setEnableSetNeedsDisplay(false);

let renderer = Renderer::new(mtm, &device, view.colorPixelFormat());
view.setDelegate(Some(ProtocolObject::from_ref(&*renderer)));
```

`MTKView` owns the drawable textures that appear on screen. The renderer becomes the view's `MTKViewDelegate`, so MetalKit calls `drawInMTKView:` every frame.

## Create Long-Term Resources

The renderer stores the Metal objects it reuses every frame:

```rust
struct RendererIvars {
    command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
}
```

The command queue submits work to the GPU. The render pipeline state is the compiled combination of the vertex shader, fragment shader, and color attachment format.

Apple's Metal 4 sample creates a `MTL4CommandQueue`, reusable command buffer, command allocators, residency sets, and per-frame buffers. This Rust version keeps the same visible rendering result but uses the classic `MTLCommandQueue` path exposed ergonomically by `objc2-metal`: it creates a fresh command buffer each frame from the long-lived queue, and the shader generates the three vertices from `vertex_id`, so no vertex buffer is required.

## Write the Shaders

The shader source is embedded in Rust as a string and compiled at startup:

```metal
#include <metal_stdlib>
using namespace metal;

struct RasterizerData {
    float4 position [[position]];
    float4 color;
};

vertex RasterizerData vertex_main(uint vertex_id [[vertex_id]]) {
    float2 positions[3] = {
        float2( 0.0,  0.8),
        float2(-0.8, -0.8),
        float2( 0.8, -0.8),
    };

    float4 colors[3] = {
        float4(1.0, 0.0, 0.0, 1.0),
        float4(0.0, 1.0, 0.0, 1.0),
        float4(0.0, 0.0, 1.0, 1.0),
    };

    RasterizerData out;
    out.position = float4(positions[vertex_id], 0.0, 1.0);
    out.color = colors[vertex_id];
    return out;
}

fragment float4 fragment_main(RasterizerData in [[stage_in]]) {
    return in.color;
}
```

The vertex shader runs three times because the draw call uses `vertexCount: 3`. Metal supplies `vertex_id` values `0`, `1`, and `2`, and the shader uses those indices to choose each corner and color.

## Create a Render Pipeline

The renderer compiles the shader source into an `MTLLibrary`, finds the two shader functions, and creates a pipeline descriptor:

```rust
let shader_source = NSString::from_str(SHADERS);
let library = device.newLibraryWithSource_options_error(&shader_source, None)?;

let vertex_function = library
    .newFunctionWithName(ns_string!("vertex_main"))
    .expect("vertex_main must exist in the shader library");
let fragment_function = library
    .newFunctionWithName(ns_string!("fragment_main"))
    .expect("fragment_main must exist in the shader library");

let pipeline_descriptor = MTLRenderPipelineDescriptor::new();
pipeline_descriptor.setVertexFunction(Some(&vertex_function));
pipeline_descriptor.setFragmentFunction(Some(&fragment_function));
```

A render pipeline also needs to know the pixel format of the color attachment it writes into. The safest value is the `MTKView`'s own `colorPixelFormat`:

```rust
let color_attachments = pipeline_descriptor.colorAttachments();
let color_attachment = unsafe { color_attachments.objectAtIndexedSubscript(0) };
color_attachment.setPixelFormat(pixel_format);

let pipeline_state = device
    .newRenderPipelineStateWithDescriptor_error(&pipeline_descriptor)
    .expect("failed to create render pipeline state");
```

This is the Rust equivalent of Apple's pipeline setup step: set the color attachment format, set the vertex shader, set the fragment shader, and ask Metal to compile a pipeline state.

## Draw a Frame

Every frame starts in `drawInMTKView`, the method required by `MTKViewDelegate`.

First, ask the view for the render pass descriptor and drawable for the current frame:

```rust
let Some(render_pass_descriptor) = view.currentRenderPassDescriptor() else {
    return;
};

let Some(drawable) = view.currentDrawable() else {
    return;
};
```

The render pass descriptor tells Metal where to render and how to clear/store the output. The drawable is the displayable texture that will show the result.

Next, create a command buffer and a render command encoder:

```rust
let Some(command_buffer) = self.ivars().command_queue.commandBuffer() else {
    return;
};

let Some(render_encoder) =
    command_buffer.renderCommandEncoderWithDescriptor(&render_pass_descriptor)
else {
    return;
};
```

The command buffer records GPU work. The render command encoder records commands for one render pass.

## Encode the Draw Command

Set the pipeline state, draw one triangle, and end the render pass:

```rust
render_encoder.setRenderPipelineState(&self.ivars().pipeline_state);
unsafe {
    render_encoder.drawPrimitives_vertexStart_vertexCount(
        MTLPrimitiveType::Triangle,
        0,
        3,
    );
}
render_encoder.endEncoding();
```

`MTLPrimitiveType::Triangle` tells Metal to interpret every three vertices as one triangle. `vertexStart` is `0`, and `vertexCount` is `3`, so Metal runs the vertex shader once for each of the three corners.

The draw call is `unsafe` in `objc2-metal` because Metal cannot fully prove at compile time that your shader and draw arguments match. Here it is valid because the shader only uses `vertex_id` values `0..3`, and the arrays in the shader contain exactly three entries.

## Present the Frame

Finally, present the drawable and commit the command buffer:

```rust
let drawable: &ProtocolObject<dyn MTLDrawable> = drawable.as_ref();
command_buffer.presentDrawable(drawable);
command_buffer.commit();
```

`presentDrawable` schedules the drawable to appear after the GPU finishes the command buffer. `commit` submits the recorded work to the queue.

## Run It

Build and run the sample:

```sh
cargo run
```

You should see a window titled "Drawing a Triangle with Metal in Rust" with a black background and one colorful triangle. Close the window to quit the app.

This implementation was compiled with `cargo check`, launched with `cargo run`, and visually verified from a screenshot of the running window.
