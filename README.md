# Metal Tutorials in Rust (100% Machine Generated)

This project refactors two Apple Metal tutorials into Rust using the `objc2` framework crates, especially `objc2-metal`.

The goal is to keep the same Metal concepts and object names from Apple's docs, while replacing Objective-C code with runnable Rust examples.

![Rendered Metal triangle](assets/triangle.png)

## Tutorials

- [Render tutorial](tutorial/render.md): Rust version of Apple's [Drawing a triangle with Metal 4](https://developer.apple.com/documentation/metal/drawing-a-triangle-with-metal-4).
- [Compute tutorial](tutorial/compute.md): Rust version of Apple's [Performing calculations on a GPU](https://developer.apple.com/documentation/Metal/performing-calculations-on-a-gpu).

## Sample Implementations

- [`src/bin/render.rs`](src/bin/render.rs): opens a MetalKit window and draws a colorful triangle.
- [`src/bin/compute.rs`](src/bin/compute.rs): runs an array-add kernel on the GPU and verifies the results on the CPU.

## Run

```sh
cargo run --bin render
cargo run --bin compute
```

## References

- [`objc2-metal` crate docs](https://docs.rs/objc2-metal/latest/objc2_metal/)
- [Apple Metal documentation](https://developer.apple.com/documentation/metal)
