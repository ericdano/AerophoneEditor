// No console window for the editor on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use aerophone_app::{cli, ui};
use eframe::egui;

fn main() -> ExitCode {
    // Windows: COM multithreaded for WinRT MIDI (Windows.Devices.Midi, which
    // also sees Bluetooth instruments). Must come before the window exists.
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // SAFETY: no reserved pointer; a failure leaves COM as it was.
        unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
    }
    // Windows release builds have no console of their own; the command-line
    // tools borrow the one they were started from.
    #[cfg(windows)]
    if std::env::args().len() > 1 {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        // SAFETY: no pointers; fails harmlessly without a console.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let port = take_option(&mut args, "--port");
    let result = match args.first().map(String::as_str) {
        // Used by the build scripts to check a packaged app starts.
        Some("--smoke") => {
            println!("{} {} started", ui::APP_NAME, env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("-h" | "--help" | "help") => {
            println!("{}", cli::USAGE);
            Ok(())
        }
        None => return gui(),
        Some(cmd) => cli::run(cmd, &args[1..], port.as_deref()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn take_option(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.remove(i);
    (i < args.len()).then(|| args.remove(i))
}

/// The window size: 1320×880, or `AE30_WINDOW=WxH` (screenshots, layouts).
fn window_size() -> [f32; 2] {
    std::env::var("AE30_WINDOW")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
        })
        .unwrap_or([1320.0, 880.0])
}

/// Show a start-up problem: Windows release builds have no console, so
/// errors written there were never seen (the app just didn't open).
fn report(msg: &str) {
    eprintln!("{msg}");
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (text, title) = (wide(msg), wide(ui::APP_NAME));
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}

/// The wgpu backends to use. Windows: DirectX 12 only. wgpu prefers Vulkan
/// when both exist, and Vulkan crashed the app outright (access violation,
/// no panic) on an Intel UHD Graphics PC with a 2021 driver where DX12 runs
/// fine (2026-11-28). `WGPU_BACKEND=vulkan|dx12|…` overrides.
#[cfg(windows)]
fn wgpu_backends() -> eframe::egui_wgpu::wgpu::Backends {
    use eframe::egui_wgpu::wgpu;
    wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12)
}

/// eframe's wgpu settings with [`wgpu_backends`].
#[cfg(windows)]
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    let mut create = WgpuSetupCreateNew::without_display_handle();
    create.instance_descriptor.backends = wgpu_backends();
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(create),
        ..Default::default()
    }
}

#[cfg(not(windows))]
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    Default::default()
}

/// Which renderer to use. Windows: wgpu (DirectX 12) when the PC has a
/// graphics adapter for it, else OpenGL; `AE30_RENDERER=glow|wgpu`
/// overrides. Elsewhere wgpu.
#[cfg(windows)]
fn renderer() -> eframe::Renderer {
    use eframe::egui_wgpu::wgpu;
    match std::env::var("AE30_RENDERER").as_deref() {
        Ok("glow") => return eframe::Renderer::Glow,
        Ok("wgpu") => return eframe::Renderer::Wgpu,
        _ => {}
    }
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu_backends()));
    let usable = adapters
        .iter()
        .any(|a| a.get_info().device_type != wgpu::DeviceType::Cpu);
    if usable {
        eframe::Renderer::Wgpu
    } else {
        eframe::Renderer::Glow
    }
}

#[cfg(not(windows))]
fn renderer() -> eframe::Renderer {
    eframe::Renderer::Wgpu
}

fn gui() -> ExitCode {
    // Started by an update: let the old version quit first.
    aerophone_app::update::after_launch();
    // A crash would otherwise close the app without a word on Windows.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        report(&format!(
            "{} stopped because of an error:\n\n{info}",
            ui::APP_NAME
        ));
    }));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(ui::APP_NAME)
        .with_app_id("ae30-patch-editor")
        .with_inner_size(window_size())
        // Small windows get the compact layout.
        .with_min_inner_size([360.0, 360.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(ui::ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }
    // Windows: drag and drop makes winit set up COM single-threaded
    // (OleInitialize), and WinRT MIDI calls then never return on the UI
    // thread, so the window never appeared. The app takes no dropped files.
    if cfg!(windows) {
        viewport = viewport.with_drag_and_drop(false);
    }
    // macOS: one unified toolbar, as in Finder or Logic — the content runs
    // under a transparent title bar and the window buttons sit on the top bar.
    if cfg!(target_os = "macos") {
        viewport = viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false);
    }
    let result = eframe::run_native(
        ui::APP_NAME,
        eframe::NativeOptions {
            viewport,
            renderer: renderer(),
            wgpu_options: wgpu_options(),
            ..Default::default()
        },
        Box::new(|cc| {
            #[allow(unused_mut)]
            let mut app = ui::App::new();
            #[cfg(target_os = "macos")]
            app.install_native_menu(&cc.egui_ctx);
            let _ = cc;
            Ok(Box::new(app))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            report(&format!("{} couldn't start:\n\n{e}", ui::APP_NAME));
            ExitCode::FAILURE
        }
    }
}
