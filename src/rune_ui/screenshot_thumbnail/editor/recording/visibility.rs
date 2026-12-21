//! Per-clip picture layers. Only the source loader can establish what the
//! clean recording and its validated timeline can reproduce.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Camera,
    Drawing,
    Clicks,
    Shortcuts,
}

impl Layer {
    pub(super) const ALL: [Self; 4] = [Self::Camera, Self::Drawing, Self::Clicks, Self::Shortcuts];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Camera => "Camera",
            Self::Drawing => "Drawing",
            Self::Clicks => "Clicks",
            Self::Shortcuts => "Shortcuts",
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Camera => "recording-camera",
            Self::Drawing => "recording-drawing",
            Self::Clicks => "recording-clicks",
            Self::Shortcuts => "recording-shortcut-layer",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Visibility {
    pub camera: bool,
    pub drawing: bool,
    pub clicks: bool,
    pub shortcuts: bool,
}

impl Visibility {
    pub(super) fn contains(self, layer: Layer) -> bool {
        match layer {
            Layer::Camera => self.camera,
            Layer::Drawing => self.drawing,
            Layer::Clicks => self.clicks,
            Layer::Shortcuts => self.shortcuts,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layers {
    captured: Option<Visibility>,
    visible: Visibility,
}

impl Layers {
    /// `None` means only the delivered movie is usable. `Some` is the
    /// captured mask, including a clean take with no effects.
    pub(crate) fn new(captured: Option<Visibility>) -> Self {
        Self {
            captured,
            visible: captured.unwrap_or_default(),
        }
    }

    pub(super) fn baked_only(self) -> bool {
        self.captured.is_none()
    }

    pub(super) fn available(self, layer: Layer) -> bool {
        self.captured.is_some_and(|mask| mask.contains(layer))
    }

    pub(super) fn first_available(self) -> Option<Layer> {
        Layer::ALL.into_iter().find(|&layer| self.available(layer))
    }

    pub(super) fn visible(self) -> Visibility {
        self.visible
    }

    pub(super) fn toggle(&mut self, layer: Layer) -> bool {
        if !self.available(layer) {
            return false;
        }
        let value = match layer {
            Layer::Camera => &mut self.visible.camera,
            Layer::Drawing => &mut self.visible.drawing,
            Layer::Clicks => &mut self.visible.clicks,
            Layer::Shortcuts => &mut self.visible.shortcuts,
        };
        *value = !*value;
        true
    }

    pub(super) fn changed(self) -> bool {
        self.visible != self.captured.unwrap_or_default()
    }

    /// Never fall back to a delivered poster, player or filmstrip for a
    /// different selection. All-hidden always needs the clean picture.
    pub(super) fn needs_clean_preview(self) -> bool {
        !self.baked_only() && (self.changed() || self.visible == Visibility::default())
    }

    pub(super) fn reset(&mut self) {
        self.visible = self.captured.unwrap_or_default();
    }
}
