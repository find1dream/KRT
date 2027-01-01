//! Alone in its process: it opens its own GPU connection, and the Vulkan loader crashes now
//! and then when other threads use theirs meanwhile.

use std::sync::mpsc;

use krt::render::Gpu;

/// A GPU error must not end the program: wgpu panics unless someone handles it.
#[test]
fn gpu_errors_are_reported() {
    let gpu = Gpu::headless().expect("a Vulkan driver");
    let (sender, reports) = mpsc::channel();
    gpu.on_loss(move || {
        let _ = sender.send(());
    });
    assert!(!gpu.has_failed());
    let _ = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::MAX,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: false,
    });
    assert!(reports.try_recv().is_ok());
    assert!(gpu.has_failed());
}
