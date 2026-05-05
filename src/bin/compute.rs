#![deny(unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use core::ptr::NonNull;
use std::mem::size_of;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{NSString, ns_string};
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary,
    MTLResourceOptions, MTLSize,
};

const SHADER_SOURCE: &str = r#"
kernel void add_arrays(device const float* inA,
                       device const float* inB,
                       device float* result,
                       uint index [[thread_position_in_grid]])
{
    // The CPU loop is replaced by a grid of GPU threads, each with its own index.
    result[index] = inA[index] + inB[index];
}
"#;
const ARRAY_LENGTH: usize = 1_024;

fn main() {
    let results = run_add_arrays();

    for (index, value) in results.iter().enumerate() {
        let expected = input_a(index) + input_b(index);
        assert!(
            (value - expected).abs() < f32::EPSILON,
            "bad result at index {index}: expected {expected}, got {value}"
        );
    }

    println!("GPU results are correct for {ARRAY_LENGTH} additions.");
    println!(
        "First values: [{:.1}, {:.1}, {:.1}, {:.1}]",
        results[0], results[1], results[2], results[3]
    );
}

fn run_add_arrays() -> Vec<f32> {
    let device = MTLCreateSystemDefaultDevice().expect("this Mac does not support Metal");

    let shader_source = NSString::from_str(SHADER_SOURCE);
    let library = device
        .newLibraryWithSource_options_error(&shader_source, None)
        .unwrap_or_else(|error| {
            panic!(
                "failed to compile Metal shader: {:?}",
                error.localizedDescription()
            )
        });

    let function = library
        .newFunctionWithName(ns_string!("add_arrays"))
        .expect("add_arrays must exist in the shader library");

    let pipeline_state = device
        .newComputePipelineStateWithFunction_error(&function)
        .unwrap_or_else(|error| {
            panic!(
                "failed to create compute pipeline state: {:?}",
                error.localizedDescription()
            )
        });

    let input_a: Vec<f32> = (0..ARRAY_LENGTH).map(input_a).collect();
    let input_b: Vec<f32> = (0..ARRAY_LENGTH).map(input_b).collect();

    let buffer_a = make_buffer_from_slice(&device, &input_a);
    let buffer_b = make_buffer_from_slice(&device, &input_b);
    let result_buffer = device
        .newBufferWithLength_options(
            ARRAY_LENGTH * size_of::<f32>(),
            MTLResourceOptions::StorageModeShared,
        )
        .expect("Metal device must create the result buffer");

    let command_queue = device
        .newCommandQueue()
        .expect("Metal device must create a command queue");
    let command_buffer = command_queue
        .commandBuffer()
        .expect("command queue must create a command buffer");
    let command_encoder = command_buffer
        .computeCommandEncoder()
        .expect("command buffer must create a compute command encoder");

    command_encoder.setComputePipelineState(&pipeline_state);
    unsafe {
        command_encoder.setBuffer_offset_atIndex(Some(&buffer_a), 0, 0);
        command_encoder.setBuffer_offset_atIndex(Some(&buffer_b), 0, 1);
        command_encoder.setBuffer_offset_atIndex(Some(&result_buffer), 0, 2);
    }

    let thread_execution_width = pipeline_state.threadExecutionWidth();
    let threads_per_threadgroup = MTLSize {
        width: thread_execution_width.min(ARRAY_LENGTH),
        height: 1,
        depth: 1,
    };
    let threads_per_grid = MTLSize {
        width: ARRAY_LENGTH,
        height: 1,
        depth: 1,
    };

    command_encoder
        .dispatchThreads_threadsPerThreadgroup(threads_per_grid, threads_per_threadgroup);
    command_encoder.endEncoding();
    command_buffer.commit();
    command_buffer.waitUntilCompleted();

    if let Some(error) = command_buffer.error() {
        panic!(
            "compute command buffer failed: {:?}",
            error.localizedDescription()
        );
    }

    let result_ptr = result_buffer.contents().as_ptr().cast::<f32>();
    unsafe { std::slice::from_raw_parts(result_ptr, ARRAY_LENGTH).to_vec() }
}

fn make_buffer_from_slice<T: Copy>(
    device: &ProtocolObject<dyn MTLDevice>,
    values: &[T],
) -> Retained<ProtocolObject<dyn MTLBuffer>> {
    let byte_len = std::mem::size_of_val(values);
    let pointer = NonNull::new(values.as_ptr() as *mut c_void).expect("slice pointer is not null");

    unsafe {
        device
            .newBufferWithBytes_length_options(
                pointer,
                byte_len,
                MTLResourceOptions::StorageModeShared,
            )
            .expect("Metal device must create an input buffer")
    }
}

fn input_a(index: usize) -> f32 {
    index as f32
}

fn input_b(index: usize) -> f32 {
    (index as f32) * 2.0
}
