#![deny(unsafe_op_in_unsafe_fn)]

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, ns_string,
};
use objc2_metal::{
    MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice,
    MTLDrawable, MTLLibrary, MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState,
};
use objc2_metal_kit::{MTKView, MTKViewDelegate};

const SHADERS: &str = r#"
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
"#;

struct RendererIvars {
    command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = RendererIvars]
    struct Renderer;

    unsafe impl NSObjectProtocol for Renderer {}

    unsafe impl MTKViewDelegate for Renderer {
        #[unsafe(method(mtkView:drawableSizeWillChange:))]
        fn drawable_size_will_change(&self, _view: &MTKView, _size: NSSize) {}

        #[unsafe(method(drawInMTKView:))]
        fn draw_in_mtk_view(&self, view: &MTKView) {
            let Some(render_pass_descriptor) = view.currentRenderPassDescriptor() else {
                return;
            };

            let Some(drawable) = view.currentDrawable() else {
                return;
            };

            let Some(command_buffer) = self.ivars().command_queue.commandBuffer() else {
                return;
            };

            let Some(render_encoder) =
                command_buffer.renderCommandEncoderWithDescriptor(&render_pass_descriptor)
            else {
                return;
            };

            render_encoder.setRenderPipelineState(&self.ivars().pipeline_state);
            unsafe {
                render_encoder.drawPrimitives_vertexStart_vertexCount(
                    MTLPrimitiveType::Triangle,
                    0,
                    3,
                );
            }
            render_encoder.endEncoding();

            let drawable: &ProtocolObject<dyn MTLDrawable> = drawable.as_ref();
            command_buffer.presentDrawable(drawable);
            command_buffer.commit();
        }
    }
);

impl Renderer {
    fn new(
        mtm: MainThreadMarker,
        device: &ProtocolObject<dyn MTLDevice>,
        pixel_format: MTLPixelFormat,
    ) -> Retained<Self> {
        let shader_source = NSString::from_str(SHADERS);
        let library = device
            .newLibraryWithSource_options_error(&shader_source, None)
            .unwrap_or_else(|error| {
                panic!(
                    "failed to compile Metal shaders: {:?}",
                    error.localizedDescription()
                )
            });

        let vertex_function = library
            .newFunctionWithName(ns_string!("vertex_main"))
            .expect("vertex_main must exist in the shader library");
        let fragment_function = library
            .newFunctionWithName(ns_string!("fragment_main"))
            .expect("fragment_main must exist in the shader library");

        let pipeline_descriptor = MTLRenderPipelineDescriptor::new();
        pipeline_descriptor.setVertexFunction(Some(&vertex_function));
        pipeline_descriptor.setFragmentFunction(Some(&fragment_function));

        let color_attachments = pipeline_descriptor.colorAttachments();
        let color_attachment = unsafe { color_attachments.objectAtIndexedSubscript(0) };
        color_attachment.setPixelFormat(pixel_format);

        let pipeline_state = device
            .newRenderPipelineStateWithDescriptor_error(&pipeline_descriptor)
            .unwrap_or_else(|error| {
                panic!(
                    "failed to create render pipeline state: {:?}",
                    error.localizedDescription()
                )
            });

        let command_queue = device
            .newCommandQueue()
            .expect("Metal device must create a command queue");

        let this = Self::alloc(mtm).set_ivars(RendererIvars {
            command_queue,
            pipeline_state,
        });

        unsafe { msg_send![super(this), init] }
    }
}

#[derive(Default)]
struct AppDelegateIvars {
    window: OnceCell<Retained<NSWindow>>,
    renderer: OnceCell<Retained<Renderer>>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn application_did_finish_launching(&self, notification: &NSNotification) {
            let mtm = self.mtm();

            let app = notification
                .object()
                .unwrap()
                .downcast::<NSApplication>()
                .unwrap();

            let device = MTLCreateSystemDefaultDevice().expect("this Mac does not support Metal");
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(640.0, 480.0));

            let view = MTKView::initWithFrame_device(MTKView::alloc(mtm), frame, Some(&device));
            view.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            view.setPreferredFramesPerSecond(60);
            view.setPaused(false);
            view.setEnableSetNeedsDisplay(false);

            let renderer = Renderer::new(mtm, &device, view.colorPixelFormat());
            view.setDelegate(Some(ProtocolObject::from_ref(&*renderer)));

            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    frame,
                    NSWindowStyleMask::Titled
                        | NSWindowStyleMask::Closable
                        | NSWindowStyleMask::Miniaturizable
                        | NSWindowStyleMask::Resizable,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { window.setReleasedWhenClosed(false) };
            window.setTitle(ns_string!("Drawing a Triangle with Metal in Rust"));
            window.setContentView(Some(&view));
            window.center();
            window.setDelegate(Some(ProtocolObject::from_ref(self)));
            window.makeKeyAndOrderFront(None);

            assert!(self.ivars().renderer.set(renderer).is_ok());
            assert!(self.ivars().window.set(window).is_ok());

            app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars::default());
        unsafe { msg_send![super(this), init] }
    }
}

fn main() {
    let mtm = MainThreadMarker::new().expect("the app must start on the main thread");

    let app = NSApplication::sharedApplication(mtm);
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}
