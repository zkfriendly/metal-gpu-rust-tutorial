# Performing Calculations on a GPU with Rust and Metal

Add two arrays on the GPU by running a Metal compute kernel from Rust with `objc2-metal`.

This tutorial is self-contained. You do not need to read the triangle tutorial first. It introduces the Metal objects you need, shows the shader, builds the Rust command sequence, and verifies the GPU output on the CPU.

The complete runnable implementation goes in `src/main.rs`, including the Metal shader source.

## Start a Rust Metal Project

Create a new binary crate:

```sh
cargo new metal
cd metal
```

This compute sample does not need a window, AppKit, or MetalKit. It only needs Foundation for `NSString`/`NSError` and Metal for the GPU objects.

Use this minimal `Cargo.toml` if you are creating only the compute project:

```toml
[package]
name = "metal"
version = "0.1.0"
edition = "2024"

[dependencies]
objc2 = "0.6"
objc2-foundation = { version = "0.3", features = ["NSError", "NSString"] }
objc2-metal = { version = "0.3", features = [
    "MTLAllocation", "MTLBuffer", "MTLCommandBuffer", "MTLCommandEncoder",
    "MTLCommandQueue", "MTLComputeCommandEncoder", "MTLComputePipeline",
    "MTLDevice", "MTLLibrary", "MTLResource", "MTLTypes",
] }
```

Replace the generated `src/main.rs` with the Rust implementation from this tutorial. The finished project should look like this:

```text
metal/
├── Cargo.toml
└── src/
    └── main.rs
```

Run it with:

```sh
cargo run
```

## What the Compute Sample Does

A CPU version of array addition looks like this:

```c
for (int index = 0; index < length; index++) {
    result[index] = inA[index] + inB[index];
}
```

The Metal version removes the loop from the shader. Instead, Rust asks Metal to launch many GPU threads, and each thread receives its own `index`:

```metal
kernel void add_arrays(device const float* inA,
                       device const float* inB,
                       device float* result,
                       uint index [[thread_position_in_grid]])
{
    result[index] = inA[index] + inB[index];
}
```

The `kernel` keyword marks this as a compute function. The `device` address space means the pointers refer to Metal buffers in GPU-visible memory. The `[[thread_position_in_grid]]` attribute gives each thread its unique array index.

## Create a Metal Device

Every Metal program starts by choosing a device. The device represents the GPU and creates the other Metal objects:

```rust
let device = MTLCreateSystemDefaultDevice().expect("this Mac does not support Metal");
```

In `objc2-metal`, most Metal objects are Objective-C protocol objects. For example, the device has the Rust type:

```rust
Retained<ProtocolObject<dyn MTLDevice>>
```

`Retained` means Rust owns a strong Objective-C reference. `ProtocolObject<dyn MTLDevice>` means the object conforms to the `MTLDevice` protocol.

## Embed and Compile the Compute Shader

For a first compute project, the simplest setup is to embed the Metal Shading Language source directly in Rust:

```metal
const SHADER_SOURCE: &str = r#"
kernel void add_arrays(device const float* inA,
                       device const float* inB,
                       device float* result,
                       uint index [[thread_position_in_grid]])
{
    result[index] = inA[index] + inB[index];
}
"#;
```

At runtime, it turns that source into an `NSString` and asks the device to compile it into an `MTLLibrary`:

```rust
let shader_source = NSString::from_str(SHADER_SOURCE);
let library = device
    .newLibraryWithSource_options_error(&shader_source, None)
    .expect("failed to compile Metal shader");
```

Then it retrieves the compute function by name:

```rust
let function = library
    .newFunctionWithName(ns_string!("add_arrays"))
    .expect("add_arrays must exist in the shader library");
```

The string `add_arrays` must match the kernel function name in `SHADER_SOURCE`.

## Create a Compute Pipeline

Metal does not run raw shader functions directly. It compiles a function into a pipeline state object:

```rust
let pipeline_state = device
    .newComputePipelineStateWithFunction_error(&function)
    .expect("failed to create compute pipeline state");
```

The compute pipeline state stores the compiled GPU code and exposes useful limits, including:

```rust
let thread_execution_width = pipeline_state.threadExecutionWidth();
```

`threadExecutionWidth` is a good default threadgroup width because it matches how the GPU likes to execute this kernel.

## Create Input and Output Buffers

The sample creates two CPU vectors:

```rust
let input_a: Vec<f32> = (0..ARRAY_LENGTH).map(input_a).collect();
let input_b: Vec<f32> = (0..ARRAY_LENGTH).map(input_b).collect();
```

Then it copies each vector into an `MTLBuffer`:

```rust
unsafe {
    device.newBufferWithBytes_length_options(
        pointer,
        byte_len,
        MTLResourceOptions::StorageModeShared,
    )
}
```

The result buffer starts empty:

```rust
let result_buffer = device
    .newBufferWithLength_options(
        ARRAY_LENGTH * size_of::<f32>(),
        MTLResourceOptions::StorageModeShared,
    )
    .expect("Metal device must create the result buffer");
```

`StorageModeShared` lets the CPU read and write the buffer's memory directly. That keeps this first compute example simple: after the GPU finishes, Rust reads the result from `result_buffer.contents()`.

## Create a Command Queue and Command Buffer

Metal records work into command buffers and submits them through a command queue:

```rust
let command_queue = device
    .newCommandQueue()
    .expect("Metal device must create a command queue");

let command_buffer = command_queue
    .commandBuffer()
    .expect("command queue must create a command buffer");
```

The command queue is long-lived in larger apps. This small sample creates one queue for one compute pass.

## Encode the Compute Pass

A compute command encoder records the commands for the compute pass:

```rust
let command_encoder = command_buffer
    .computeCommandEncoder()
    .expect("command buffer must create a compute command encoder");
```

First, bind the pipeline:

```rust
command_encoder.setComputePipelineState(&pipeline_state);
```

Then bind the three buffers at the same argument indices used by the shader:

```rust
unsafe {
    command_encoder.setBuffer_offset_atIndex(Some(&buffer_a), 0, 0);
    command_encoder.setBuffer_offset_atIndex(Some(&buffer_b), 0, 1);
    command_encoder.setBuffer_offset_atIndex(Some(&result_buffer), 0, 2);
}
```

These indices map directly to the kernel parameters:

```metal
kernel void add_arrays(device const float* inA,    // index 0
                       device const float* inB,    // index 1
                       device float* result,       // index 2
                       uint index [[thread_position_in_grid]])
```

The buffer binding calls are `unsafe` because Metal cannot prove that the buffer contents match the shader's expected pointer types. In this sample, each buffer contains `f32` values and the shader uses `float*`, so the binding is valid.

## Dispatch GPU Threads

The sample launches one thread per array element:

```rust
let threads_per_grid = MTLSize {
    width: ARRAY_LENGTH,
    height: 1,
    depth: 1,
};
```

The threadgroup size uses the pipeline's `threadExecutionWidth`:

```rust
let threads_per_threadgroup = MTLSize {
    width: pipeline_state.threadExecutionWidth().min(ARRAY_LENGTH),
    height: 1,
    depth: 1,
};
```

Now dispatch the work:

```rust
command_encoder.dispatchThreads_threadsPerThreadgroup(
    threads_per_grid,
    threads_per_threadgroup,
);
```

`dispatchThreads` tells Metal the total number of logical threads. Metal creates enough threadgroups to cover that grid.

## Finish and Submit the Work

End the encoder, commit the command buffer, and wait for completion:

```rust
command_encoder.endEncoding();
command_buffer.commit();
command_buffer.waitUntilCompleted();
```

This sample waits synchronously because it is a tutorial command-line program. A UI app would usually avoid blocking the main thread.

After the wait, check whether Metal reported an error:

```rust
if let Some(error) = command_buffer.error() {
    panic!("compute command buffer failed: {:?}", error.localizedDescription());
}
```

## Read and Verify the Results

Because the result buffer uses `StorageModeShared`, Rust can read the GPU output through `contents()`:

```rust
let result_ptr = result_buffer.contents().as_ptr().cast::<f32>();
let results = unsafe { std::slice::from_raw_parts(result_ptr, ARRAY_LENGTH).to_vec() };
```

The binary verifies every element:

```rust
for (index, value) in results.iter().enumerate() {
    let expected = input_a(index) + input_b(index);
    assert!(
        (value - expected).abs() < f32::EPSILON,
        "bad result at index {index}: expected {expected}, got {value}"
    );
}
```

For this sample, `input_a(index)` is `index`, and `input_b(index)` is `index * 2`, so the first results are `0.0`, `3.0`, `6.0`, and `9.0`.

## Run It

Run the compute sample:

```sh
cargo run
```

Expected output:

```text
GPU results are correct for 1024 additions.
First values: [0.0, 3.0, 6.0, 9.0]
```

This compute implementation was compiled with `cargo check` and tested with `cargo run`.
