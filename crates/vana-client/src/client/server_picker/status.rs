//! Local installation state only. No network traffic or full DAT scan while scrolling.
use super::*;

pub(super) fn ready_check(p: &egui::Painter, dot: egui::Pos2, u: f32, ink: C) {
    p.line(vec![dot + vec2(-4., 0.) * u, dot + vec2(-1., 3.) * u, dot + vec2(4., -3.) * u], Stroke::new(1.8 * u, ink));
}

#[derive(Clone, Copy)]
pub(super) enum FileState {
    Offline,
    Ready,
    Missing,
    Resume,
    Setup,
    Check,
}

pub(super) fn base_for(p: &ServerProfile) -> PathBuf {
    folder_pick::storage_root().join("Game/Vana/Bases").join(p.key().replace(':', "_"))
}

impl FileState {
    pub(super) fn for_profile(cfg: &Config, p: &ServerProfile) -> Self {
        if cfg.login_adapter_for(p).is_err() {
            return Self::Offline;
        }
        if cfg.server_files_needed.contains(&p.key()) && Picker::folder_for(cfg, p).is_none() {
            return Self::Missing;
        }
        if let Some(dir) = Picker::folder_for(cfg, p) {
            if checked_folder(&dir, p).is_ok() {
                return Self::Ready;
            }
            if horizon::check_owner(&dir, &p.host).is_ok()
                && (firstrun::interrupted_install(&dir) || horizon::pending(&dir))
            {
                return Self::Resume;
            }
            if cfg.server_game_dirs.contains_key(&p.key()) || dir.join("FINAL FANTASY XI").exists() {
                return Self::Check;
            }
        }
        let base = base_for(p);
        let old = folder_pick::storage_root().join("Game/Vana/Bases").join(config::OLD_CATSEYE);
        if firstrun::interrupted_install(&base)
            || p.key() == distribution::CAT
                && (base.join("FINAL FANTASY XI").is_dir()
                    || firstrun::interrupted_install(&old)
                    || old.join("FINAL FANTASY XI").is_dir())
        {
            return Self::Resume;
        }
        Self::Setup
    }

    pub(super) fn badge(self, p: &egui::Painter, r: Rect, u: f32) -> f32 {
        let (text, ink, bg) = match self {
            Self::Offline => ("Offline", dashboard::MUTE, C::from_rgb(33, 51, 71)),
            Self::Ready => ("Ready", C::from_rgb(133, 240, 197), C::from_rgb(14, 61, 58)),
            Self::Missing => ("Needs files", dashboard::GOLD, C::from_rgb(68, 49, 33)),
            Self::Resume => ("Resume", dashboard::GOLD, C::from_rgb(68, 49, 33)),
            Self::Setup => ("Set up", dashboard::MUTE, C::from_rgb(33, 51, 71)),
            Self::Check => ("Check files", C::from_rgb(255, 170, 163), C::from_rgb(72, 37, 45)),
        };
        let width = if matches!(self, Self::Check | Self::Missing) { 102. } else { 87. };
        let center = r.right_center() - vec2(31. + width / 2., 0.) * u;
        let rect = Rect::from_center_size(center, vec2(width, 25.) * u);
        p.rect_filled(rect, 13. * u, bg);
        let dot = rect.left_center() + vec2(13., 0.) * u;
        if matches!(self, Self::Ready) {
            ready_check(p, dot, u, ink);
        } else {
            p.circle_filled(dot, 2.8 * u, ink);
        }
        p.text(center + vec2(6., 0.) * u, Align2::CENTER_CENTER, text, FontId::proportional(13.5 * u), ink);
        (width + 40.) * u
    }
}

impl Picker {
    /// A manual connection can try the existing clean base without editing it or downloading again.
    pub(super) fn try_folder(&self, cfg: &Config) -> Option<PathBuf> {
        let p = &self.chosen;
        if let Some(folder) = self.dir(cfg) {
            return checked_folder(&folder, p).ok();
        }
        if guide(&p.host).is_some() {
            return None;
        }
        let bases = folder_pick::storage_root().join("Game/Vana/Bases");
        [
            cfg.game_dir.clone(),
            base_for(p),
            bases.join(distribution::CAT),
            bases.join(config::OLD_CATSEYE),
            folder_pick::storage_root().join("Game/FFXI-ready/Program Files/PlayOnline/SquareEnix"),
        ]
        .into_iter()
        .filter(|d| !horizon::managed(&d.join("FINAL FANTASY XI")))
        .find_map(|d| checked_folder(&d, p).ok())
    }
}
