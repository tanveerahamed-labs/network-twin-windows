//! Native Windows presentation. Surface selection must not change the review or start it twice.
use super::{App, PRODUCT};
use eframe::{
    NativeOptions, Renderer,
    egui::ViewportBuilder,
    egui_wgpu::{SurfaceErrorAction, WgpuConfiguration, WgpuSetupCreateNew},
};
use std::{cell::Cell, io::Write, sync::Arc};
use wgpu::{Backends, DeviceType, InstanceDescriptor, PowerPreference, PresentMode};

fn options(viewport: ViewportBuilder, paced: bool, renderer: Renderer) -> NativeOptions {
    // WGPU selects a compatible adapter for the actual surface. DX12 can
    // enumerate the system software adapter as well as hardware devices.
    let setup = WgpuSetupCreateNew {
        instance_descriptor: InstanceDescriptor {
            backends: Backends::DX12,
            ..Default::default()
        },
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    };
    let defaults = WgpuConfiguration::default();
    let on_error = defaults.on_surface_error.clone();
    NativeOptions {
        viewport,
        renderer,
        vsync: !paced,
        wgpu_options: WgpuConfiguration {
            wgpu_setup: setup.into(),
            present_mode: if paced {
                PresentMode::AutoNoVsync
            } else {
                PresentMode::AutoVsync
            },
            // Restore a lost swap chain in place. An outdated surface while
            // minimized still follows egui's ordinary skip-frame behavior.
            on_surface_error: Arc::new(move |error| match error {
                wgpu::SurfaceError::Lost => SurfaceErrorAction::RecreateSurface,
                other => on_error(other),
            }),
            ..defaults
        },
        ..Default::default()
    }
}

fn label(cc: &eframe::CreationContext<'_>) -> &'static str {
    if let Some(state) = &cc.wgpu_render_state {
        return match state.adapter.get_info().device_type {
            DeviceType::Cpu => "dx12-cpu",
            DeviceType::IntegratedGpu | DeviceType::DiscreteGpu => "dx12-hardware",
            _ => "dx12-other",
        };
    }
    "glow"
}

fn reason(error: &eframe::egui_wgpu::WgpuError) -> &'static str {
    use eframe::egui_wgpu::WgpuError;
    match error {
        WgpuError::RequestAdapterError(_) | WgpuError::CustomNativeAdapterSelectionError(_) => {
            "adapter"
        }
        WgpuError::RequestDeviceError(_) => "device",
        WgpuError::NoSurfaceFormatsAvailable | WgpuError::CreateSurfaceError(_) => "surface",
        WgpuError::HandleError(_) => "window-handle",
    }
}

pub(super) fn run(viewport: ViewportBuilder, paced: bool) -> eframe::Result {
    let started = Cell::new(false);
    let launch = |renderer| {
        eframe::run_native(
            PRODUCT,
            options(viewport.clone(), paced, renderer),
            Box::new(|cc| {
                started.set(true);
                let _ = writeln!(std::io::stderr(), "NT_RENDERER={}", label(cc));
                Ok(Box::new(App::start(cc, paced)))
            }),
        )
    };
    let glow = std::env::args_os().skip(1).any(|a| a == "--glow");
    let mut retried = false;
    let result = if glow {
        launch(Renderer::Glow)
    } else {
        match launch(Renderer::Wgpu) {
            // Never repeat a session after application state has been initialized.
            Err(eframe::Error::Wgpu(error)) if !started.get() => {
                retried = true;
                let _ = writeln!(
                    std::io::stderr(),
                    "NT_RENDERER_RETRY=dx12-to-glow reason={}",
                    reason(&error)
                );
                launch(Renderer::Glow)
            }
            result => result,
        }
    };
    if result.is_err() && !started.get() {
        let message = if glow {
            "The OpenGL window could not start. Launch NetworkTwin.exe without --glow to use Direct3D 12."
        } else if retried {
            "Neither Direct3D 12 nor OpenGL could open a window. Check your Windows display session and graphics driver before trying again."
        } else {
            "The application window could not start. Check that an interactive Windows display session is available."
        };
        rfd::MessageDialog::new()
            .set_title("Network Twin startup error")
            .set_level(rfd::MessageLevel::Error)
            .set_description(message)
            .show();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui_wgpu::WgpuSetup;

    #[test]
    fn windows_surface_selection_keeps_both_timing_modes() {
        for paced in [true, false] {
            for renderer in [Renderer::Wgpu, Renderer::Glow] {
                let opts = options(ViewportBuilder::default(), paced, renderer);
                assert_eq!(opts.renderer, renderer);
                assert_eq!(opts.vsync, !paced);
                assert!(opts.run_and_return);
                let config = opts.wgpu_options;
                let WgpuSetup::CreateNew(setup) = config.wgpu_setup else {
                    panic!("unexpected shared device")
                };
                assert_eq!(setup.instance_descriptor.backends, Backends::DX12);
                assert_eq!(
                    config.present_mode,
                    if paced {
                        PresentMode::AutoNoVsync
                    } else {
                        PresentMode::AutoVsync
                    }
                );
            }
        }
    }

    #[test]
    fn a_lost_surface_is_reconfigured_without_restarting_the_app() {
        let action = options(ViewportBuilder::default(), false, Renderer::Wgpu)
            .wgpu_options
            .on_surface_error;
        assert!(matches!(
            action(wgpu::SurfaceError::Lost),
            SurfaceErrorAction::RecreateSurface
        ));
        assert!(matches!(
            action(wgpu::SurfaceError::Outdated),
            SurfaceErrorAction::SkipFrame
        ));
    }
}
