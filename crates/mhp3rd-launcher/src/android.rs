#![cfg(target_os = "android")]
include!("main.rs");
mod platform;

#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    let Some(root) = app.internal_data_path() else {
        return;
    };
    if std::fs::create_dir_all(&root)
        .and_then(|_| std::env::set_current_dir(&root))
        .is_err()
    {
        return;
    }
    std::env::set_var("TMPDIR", &root);
    let mut options = eframe::NativeOptions {
        android_app: Some(app),
        run_and_return: false,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    // Share the renderer with the window so source and interpolated frames
    // stay on the GPU. Older devices keep the OpenGL presentation path.
    let config = LauncherConfig::load();
    if config.vulkan && config.direct_vulkan {
        match psp_hle::ge::VulkanDevice::new() {
            Ok(vk) => {
                options.renderer = eframe::Renderer::Wgpu;
                options.wgpu_options.wgpu_setup =
                    egui_wgpu::WgpuSetup::Existing(egui_wgpu::WgpuSetupExisting {
                        instance: vk.instance,
                        adapter: vk.adapter,
                        device: vk.device,
                        queue: vk.queue,
                    });
            }
            Err(error) => eprintln!("Using OpenGL display: {error}"),
        }
    }
    if let Err(err) = eframe::run_native(
        "MHP3rd Unite",
        options,
        Box::new(|cc| Ok(Box::new(LauncherApp::new(cc)))),
    ) {
        eprintln!("Launcher failed: {err}");
    }
}
