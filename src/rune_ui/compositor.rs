//! The window's compositor: the UI through the first run's GPU stage or the practice
//! game's strike and burn while they show.

use std::sync::Arc;

use crate::rune_ui::Ui;
use crate::rune_ui::onboarding_kit;
use rune::wgpu;

/// The window's compositor: the UI, through the first run's GPU stage or
/// the practice game's strike and burn while they show.
#[derive(Default)]
struct CompositorResources {
    onboarding: Option<onboarding_kit::gpu_stage::OnboardingGpu>,
    game: Option<onboarding_kit::game::fx::GameFx>,
}

/// Shared handle so `on_close` can drop compositor GPU pipelines immediately
/// before `release_gpu_when_closed()` drops the device, preventing a stale
/// `wgpu::RenderPipeline` / `Buffer` from pinning `ID3D12Device` at rest.
static COMPOSITOR_RESOURCES: std::sync::Mutex<Option<Arc<std::sync::Mutex<CompositorResources>>>> =
    std::sync::Mutex::new(None);

pub(super) fn release_compositor_resources() {
    if let Some(shared) = COMPOSITOR_RESOURCES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
    {
        let mut resources = shared.lock().unwrap_or_else(|error| error.into_inner());
        resources.onboarding = None;
        resources.game = None;
    }
}

#[derive(Default)]
pub(crate) struct WindowCompositor {
    resources: Arc<std::sync::Mutex<CompositorResources>>,
    /// The device whose backend `process.log` names (and whose pipelines
    /// `resources` were built on).
    logged: Option<rune::compose::DeviceKey>,
    /// Whether the last frame painted custom onboarding/game GPU content.
    /// Returning `false` from `draws_own` lets Rune skip GPU submissions on
    /// unchanged idle polls.
    drew_own: bool,
}

impl WindowCompositor {
    pub(super) fn shared() -> Self {
        let comp = Self::default();
        *COMPOSITOR_RESOURCES
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(comp.resources.clone());
        comp
    }
}

impl rune::compose::Compositor<Ui> for WindowCompositor {
    fn features(&self) -> wgpu::Features {
        // One device shared with the HUD overlay.
        crate::rune_hud::Painter::FEATURES
    }

    fn draws_own(&self) -> bool {
        self.drew_own
    }

    fn render(&mut self, f: &mut rune::compose::Frame<'_, Ui>) {
        let mut resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.logged != Some(f.device_key()) {
            // Drop any pipelines/buffers made on a prior device before
            // rebuilding on the new device.
            resources.onboarding = None;
            resources.game = None;
            self.logged = Some(f.device_key());
            tracing::info!(gpu = %rune::describe_gpu(f.device), "window draws");
        }
        let has_game =
            f.rt.marks
                .iter()
                .any(|&m| onboarding_kit::game::fx::is_game_mark(m));
        let has_onboard =
            f.rt.marks
                .iter()
                .any(|&m| onboarding_kit::gpu_stage::is_onboard_mark(m));
        if has_game {
            // The game's HUD is onboarding's: its draw hook paints both.
            let CompositorResources { onboarding, game } = &mut *resources;
            let hud = onboarding_kit::gpu_stage::OnboardingGpu::for_frame(onboarding, f);
            game.get_or_insert_with(|| onboarding_kit::game::fx::GameFx::new(f.device))
                .render(f, hud);
            self.drew_own = true;
        } else if has_onboard {
            resources.game = None;
            onboarding_kit::gpu_stage::warm_later_pipelines(f.device, f.format);
            onboarding_kit::gpu_stage::OnboardingGpu::for_frame(&mut resources.onboarding, f)
                .render(f);
            self.drew_own = true;
        } else {
            // Release onboarding/game GPU resources as soon as normal Settings
            // panes show so no pipelines linger into idle or window close.
            resources.onboarding = None;
            resources.game = None;
            self.drew_own = false;
            f.draw_ui();
        }
        onboarding_kit::live::frame_drawn();
    }
}
