//! Touch pages for Android setup and server selection.
mod app_update {
    #[derive(Default, Clone)]
    pub(super) struct Updates;

    impl Updates {
        pub(super) fn page(&mut self, _ui: &mut egui::Ui, _u: f32) -> bool {
            true
        }

        pub(super) fn badge(&mut self, _ctx: &egui::Context) -> Option<(String, egui::Color32, f32)> {
            None
        }
    }

    pub(super) fn version() -> &'static str {
        concat!("v", env!("CARGO_PKG_VERSION"))
    }
}
mod dashboard;
mod downloads;
use super::distribution::overlay;
use downloads::{Provider, Request};
mod pages;
pub(super) mod progress;
mod removal;
mod status;
mod storage;
use super::{distribution, firstrun, folder_pick, horizon, modern};
use crate::config::{self, Config, ServerProfile};
use crate::dat::library;
use egui::{Align2, Color32 as C, FontId, Key, Rect, RichText, Stroke, StrokeKind, Ui, vec2};
use status::FileState;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread::JoinHandle,
};
#[cfg(target_os = "android")]
pub(super) use storage::changing as changing_files;

pub(super) const HORIZON: &str = "play.horizonxi.com";
pub(super) fn signup(host: &str) -> Option<&'static str> {
    match host.to_ascii_lowercase().as_str() {
        horizon::DREAMS => Some("New to VanaDreams? Enter a username and password, then tap Create account."),
        overlay::SUPERNOVA => Some("New to Supernova? Enter a username and password, then tap Create account."),
        _ => None,
    }
}
const RETAIL: &str = "PlayOnline";

fn profiles() -> PathBuf {
    folder_pick::storage_root().join("Game/Vana/Library/profiles")
}

fn profile_root(p: &ServerProfile) -> PathBuf {
    let root = profiles().join(p.key().replace(':', "_"));
    if p.key() == distribution::CAT && !root.exists() {
        let old = profiles().join(config::OLD_CATSEYE);
        if horizon::installed_source(&old.join("SquareEnix")).as_deref() == Some("catseye:main") {
            return old;
        }
    }
    root
}

pub fn horizon_profile() -> ServerProfile {
    preset("HorizonXI", HORIZON)
}
pub fn selected_name(cfg: &Config) -> String {
    let current = ServerProfile::from_config(cfg);
    if let Some(p) = cfg.server_profiles.get(&current.key()) {
        return p.name.clone();
    }
    match current.host.as_str() {
        HORIZON => "HorizonXI",
        horizon::DREAMS => "VanaDreams",
        overlay::PHOENIX => "Phoenix",
        overlay::SUPERNOVA => "Supernova",
        distribution::CAT => "CatsEyeXI",
        "playonline" => "Retail",
        _ => "Choose server…",
    }
    .into()
}

fn preset(name: &str, host: &str) -> ServerProfile {
    ServerProfile { name: name.into(), host: host.into(), auth: 54231, data: 54230, view: 54001 }
}

fn guide(host: &str) -> Option<(&'static str, &'static str)> {
    match host {
        distribution::CAT => Some((
            "Create your character on the CatsEyeXI website before signing in.",
            "https://catseyexi.com/download",
        )),
        HORIZON => Some(("HorizonXI includes the full game.", "https://horizonxi.com/play-now")),
        horizon::DREAMS => Some(("VanaDreams includes the full game.", "https://vanadreams.org/download")),
        overlay::PHOENIX => Some((
            "Register on the Phoenix website. Check client approval with Phoenix before playing.",
            "https://phoenix-xi.com/getting-started",
        )),
        overlay::SUPERNOVA => Some((
            "Supernova uses the updated Square Enix game and custom DATs.",
            "https://supernovaffxi.wordpress.com/get-started-on-supernova/client-installation/",
        )),
        _ => None,
    }
}

pub enum Action {
    Removed(Vec<ServerProfile>),
    RemoveServer(ServerProfile),
    SaveStartupDats(String, Vec<String>),
    Stay,
    Close,
    Play,
    PlayUpdated,
    Manual,
    Toggle(&'static str),
    Use(ServerProfile, PathBuf, Option<ServerProfile>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Page {
    Remove,
    ConfirmDelete,
    Dashboard,
    AppUpdate,
    Preferences,
    Library,
    Verify,
    Files,
    Install,
    ConfirmScan { play: bool },
    Storage,
    Home,
    Details,
    Edit,
    Custom,
    RepoDats,
    Folders,
    Manifest,
    ConfirmBase,
    Review,
    Inspect,
    Busy,
}

struct Form {
    name: String,
    host: String,
    ports: [String; 3],
    repo: String,
    advanced: bool,
}
impl Form {
    fn connection(p: &ServerProfile) -> Self {
        let repo = config::ServerCatalogues::load()
            .get(&config::server_catalogue_key_login(&p.host, p.auth))
            .map(|e| e.repo.clone())
            .unwrap_or_default();
        Self {
            name: p.name.clone(),
            host: p.host.clone(),
            ports: [p.auth, p.data, p.view].map(|x| x.to_string()),
            repo,
            advanced: false,
        }
    }

    fn profile(&self) -> Result<ServerProfile, String> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err("Enter a host or IPv4 address to continue.".into());
        }
        if host.eq_ignore_ascii_case(config::RETIRED_HOST) {
            return Err("This server is no longer supported.".into());
        }
        if host.eq_ignore_ascii_case(config::OLD_CATSEYE) {
            return Err("Use server.catseyexi.com for CatsEyeXI.".into());
        }
        if host.contains('.')
            && host.bytes().all(|c| c == b'.' || c.is_ascii_digit())
            && host.parse::<std::net::Ipv4Addr>().is_err()
        {
            return Err("Enter an IPv4 address such as 192.168.1.20.".into());
        }
        let name = if self.name.trim().is_empty() { host.chars().take(32).collect() } else { self.name.clone() };
        let port = |n: usize| {
            self.ports[n]
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|&p| p > 0)
                .ok_or_else(|| format!("{} port must be 1 to 65535.", ["Login", "Data", "View"][n]))
        };
        ServerProfile::new(&name, host, port(0)?, port(1)?, port(2)?)
    }
}

struct Inspection {
    dir: PathBuf,
    mapped: usize,
    present: usize,
    total: usize,
    commands: Result<(), String>,
    emotes: bool,
}

fn inspect(dir: &Path, progress: &horizon::Progress) -> anyhow::Result<Inspection> {
    let game = dir.join("FINAL FANTASY XI");
    let index = crate::dat::DatIndex::open_stock(&game)?;
    let (mapped, files) = index.mapped_files();
    let total = files.len();
    let mut present = 0;
    for (n, id) in files.into_iter().enumerate() {
        if n % 256 == 0 {
            anyhow::ensure!(!progress.cancel.load(std::sync::atomic::Ordering::Relaxed), "File check cancelled.");
            *progress.message.lock().unwrap() = format!("Checking DAT files   {n} / {total}");
        }
        if let Some(file) = index.path(id)
            && file.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            present += 1;
        }
    }
    anyhow::ensure!(mapped > 0, "Empty DAT tables. Choose a complete installation.");
    let dll = std::fs::read(crate::dat::ffximain(&game))?;
    let commands = super::textcmd::check_basic_commands(&dll);
    let emotes = index.path(7025).is_some_and(|p| p.is_file());
    Ok(Inspection { dir: dir.to_owned(), mapped, present, total, commands, emotes })
}

enum Finished {
    BasesShared,
    ConfirmScan { play: bool },
    Removed(Vec<ServerProfile>),
    Play(bool),
    Ready(PathBuf),
    Profile(ServerProfile, horizon::Plan),
    Review(horizon::Plan),
    Inspected(Inspection),
}

enum RepoDatsState {
    Loading {
        profile_key: String,
        cat_key: String,
        slot: Arc<std::sync::Mutex<Option<Result<Vec<super::catalogue::Entry>, String>>>>,
    },
    Ready {
        profile_key: String,
        cat_key: String,
        entries: Vec<super::catalogue::Entry>,
        selected: Vec<String>,
        installing: Option<Arc<std::sync::atomic::AtomicU32>>,
        install_done: Option<Arc<std::sync::Mutex<Option<Result<String, String>>>>>,
    },
    Error {
        profile_key: String,
        cat_key: String,
        err: String,
    },
}

pub struct Picker {
    checked_bases: bool,
    removal: Option<removal::Removal>,
    repo_dats: Option<RepoDatsState>,
    launcher: bool,
    app_update: app_update::Updates,
    inspecting: bool,
    ready_cache: Option<(std::time::Instant, bool)>,
    states: Vec<FileState>,
    storage: storage::Usage,
    meter: Arc<std::sync::Mutex<progress::Meter>>,
    resume_update: bool,
    art: Option<egui::TextureHandle>,
    logo: Option<egui::TextureHandle>,
    import_profile: bool,
    page: Page,
    setup: bool,
    nav: Nav,
    home_row: usize,
    opening: bool,
    retail: ServerProfile,
    private: Vec<ServerProfile>,
    retired: Vec<ServerProfile>,
    chosen: ServerProfile,
    form: Form,
    cwd: PathBuf,
    source: String,
    pub(super) note: String,
    history: Vec<(Page, usize)>,
    after_storage: Page,
    inspection: Option<Inspection>,
    plan: Option<horizon::Plan>,
    worker: Option<JoinHandle<anyhow::Result<Finished>>>,
    progress: Arc<horizon::Progress>,
    base: Option<Arc<crate::install::Progress>>,
    theme: modern::Theme,
}

#[derive(Default)]
struct Nav {
    row: usize,
    count: usize,
    next: usize,
    activate: bool,
    moved: bool,
    edit: Option<egui::Id>,
}

impl Nav {
    // Preserve hardware navigation and Android Back without displaying an overlay.
    fn input(&mut self, ctx: &egui::Context) -> bool {
        self.activate = false;
        self.moved = false;
        self.next = 0;
        let mut back = false;
        let editing = self.edit.is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
        if !editing {
            self.edit = None;
        }
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key { key, pressed: true, repeat, .. } = e else { return true };
                let delta = match key {
                    Key::ArrowDown | Key::Tab => 1,
                    Key::ArrowUp => -1,
                    Key::ArrowRight if !editing => 1,
                    Key::ArrowLeft if !editing => -1,
                    Key::Enter => {
                        if !repeat {
                            self.activate = true;
                        }
                        0
                    }
                    Key::Escape => {
                        back = true;
                        0
                    }
                    _ => return true,
                };
                if delta != 0 && self.count > 0 {
                    self.row = (self.row as i32 + delta).rem_euclid(self.count as i32) as usize;
                    self.moved = true;
                }
                false
            })
        });
        if (back || self.activate || self.moved)
            && let Some(id) = self.edit.take()
        {
            ctx.memory_mut(|m| m.surrender_focus(id));
            self.activate = false;
            back = false;
        }
        back
    }

    fn button(&mut self, ui: &mut Ui, u: f32, label: &str, detail: &str) -> bool {
        self.row_button(ui, u, label, detail, None)
    }

    fn row_button(&mut self, ui: &mut Ui, u: f32, label: &str, detail: &str, switch: Option<bool>) -> bool {
        self.row(ui, u, label, detail, switch, None)
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        u: f32,
        label: &str,
        detail: &str,
        switch: Option<bool>,
        state: Option<FileState>,
    ) -> bool {
        let i = self.next;
        self.next += 1;
        let focused = ui.is_enabled() && i == self.row;
        let height = if detail.is_empty() { 43. } else { 47. };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height * u), egui::Sense::click());
        if focused && (self.moved || self.count == 0) {
            response.scroll_to_me(None)
        }
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let over = focused || response.is_pointer_button_down_on();
        let edge = if over { dashboard::GOLD } else { C::from_rgb(46, 67, 91) };
        p.rect(
            rect,
            8. * u,
            if over { C::from_rgb(26, 52, 78) } else { C::from_rgb(16, 32, 51) },
            Stroke::new(if over { 1.6 * u } else { u }, edge),
            StrokeKind::Inside,
        );
        let left = rect.left_center() + vec2(15. * u, 0.);
        let reserve = if let Some(state) = state {
            state.badge(&p, rect, u)
        } else if switch.is_some() {
            62. * u
        } else {
            28. * u
        };
        let text =
            p.with_clip_rect(Rect::from_min_max(rect.min, rect.max - vec2(reserve, 0.)).intersect(p.clip_rect()));
        text.text(
            left - vec2(0., if detail.is_empty() { 0. } else { 9. * u }),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(16. * u),
            C::from_rgb(240, 249, 255),
        );
        if !detail.is_empty() {
            text.text(
                left + vec2(0., 10. * u),
                Align2::LEFT_CENTER,
                detail,
                FontId::proportional(12.5 * u),
                C::from_rgb(169, 212, 237),
            );
        }
        if let Some(on) = switch {
            let at = rect.right_center() - vec2(34. * u, 0.);
            let track = if on { dashboard::SKY } else { C::from_rgb(72, 91, 113) };
            p.rect_filled(Rect::from_center_size(at, vec2(37., 21.) * u), 11. * u, track);
            p.circle_filled(
                at + vec2(if on { 8. * u } else { -8. * u }, 0.),
                7.5 * u,
                if on { C::from_rgb(7, 28, 40) } else { C::WHITE },
            );
        } else {
            let at = rect.right_center() - vec2(17. * u, 0.);
            p.line(
                vec![at + vec2(-3., -5.) * u, at + vec2(2., 0.) * u, at + vec2(-3., 5.) * u],
                Stroke::new(1.7 * u, if over { edge } else { dashboard::SKY }),
            );
        }
        if !ui.is_enabled() {
            return false;
        }
        if response.clicked_by(egui::PointerButton::Primary) {
            self.row = i;
            return true;
        }
        focused && self.activate
    }

    fn text(&mut self, ui: &mut Ui, u: f32, label: &str, value: &mut String, limit: usize) {
        let i = self.next;
        self.next += 1;
        let focused = self.row == i;
        ui.label(RichText::new(label).size(13. * u).color(if focused {
            C::from_rgb(96, 233, 255)
        } else {
            C::LIGHT_GRAY
        }));
        let resp = ui.add_sized(
            [ui.available_width(), 32. * u],
            egui::TextEdit::singleline(value).font(FontId::proportional(16. * u)).char_limit(limit),
        );
        if focused && self.moved {
            resp.scroll_to_me(None)
        }
        if focused && self.activate || resp.clicked() {
            resp.request_focus();
            self.row = i;
        }
        if resp.has_focus() {
            self.edit = Some(resp.id);
        }
        if focused {
            ui.painter().rect_stroke(
                resp.rect.expand(1.),
                4.,
                Stroke::new(u, C::from_rgb(96, 233, 255)),
                StrokeKind::Outside,
            );
        }
    }
}
impl Picker {
    pub fn new(cfg: &Config) -> Self {
        let mut private = vec![
            preset("HorizonXI", HORIZON),
            preset("CatsEyeXI", distribution::CAT),
            preset("VanaDreams", horizon::DREAMS),
            preset("Phoenix", overlay::PHOENIX),
            preset("Supernova", overlay::SUPERNOVA),
        ];
        let retail = preset("Retail", RETAIL);
        let active_profile = ServerProfile::from_config(cfg);
        let active_configured = active_profile.key() != retail.key()
            && (active_profile.host != "127.0.0.1"
                || cfg.logins.iter().any(|l| l.server == active_profile.host)
                || cfg.server_game_dirs.contains_key(&active_profile.host)
                || cfg.server_profiles.contains_key(&active_profile.key()));
        if active_configured && !private.iter().any(|p| p.key() == active_profile.key()) {
            private.push(active_profile.clone());
        }
        for profile in cfg.server_profiles.values() {
            if profile.key() != retail.key() && !private.iter().any(|p| p.key() == profile.key()) {
                private.push(profile.clone());
            }
        }
        // Keep the addresses from earlier builds, including a mapped folder with no successful login yet.
        for host in
            cfg.logins.iter().filter(|l| l.profile.is_empty()).map(|l| &l.server).chain(cfg.server_game_dirs.keys())
        {
            if let Ok(p) = ServerProfile::new(host, host, 54231, 54230, 54001)
                && p.host != config::OLD_CATSEYE
                && !cfg.server_connections.values().any(|c| c.host == p.host)
                && !private.iter().any(|e| e.key() == p.key())
            {
                private.push(p);
            }
        }
        // Keep retired folders in the storage accounting without restoring a server row on upgrade.
        let retired = private
            .extract_if(.., |p| p.host == config::RETIRED_HOST)
            .map(|mut p| {
                p.name = "Retired installation".into();
                p
            })
            .collect();
        let active = ServerProfile::from_config(cfg).key();
        // The two fixed rows are Retail and Custom server. The divider has no focus stop.
        let current = private.iter().position(|p| p.key() == active);
        let home_row = current.map_or(0, |i| i + 2);
        Self {
            chosen: current.map_or_else(|| retail.clone(), |i| private[i].clone()),
            removal: None,
            launcher: false,
            app_update: Default::default(),
            checked_bases: false,
            inspecting: false,
            ready_cache: None,
            states: Vec::new(),
            storage: Default::default(),
            meter: Default::default(),
            resume_update: false,
            art: None,
            logo: None,
            import_profile: false,
            nav: Nav { row: home_row, count: private.len() + 2, ..Default::default() },
            retail,
            private,
            retired,
            home_row,
            opening: true,
            page: Page::Home,
            setup: false,
            form: Form {
                name: String::new(),
                host: String::new(),
                ports: ["54231".into(), "54230".into(), "54001".into()],
                repo: String::new(),
                advanced: false,
            },
            repo_dats: None,
            cwd: folder_pick::storage_root(),
            history: Vec::new(),
            after_storage: Page::Home,
            source: String::new(),
            note: String::new(),
            plan: None,
            inspection: None,
            worker: None,
            progress: Default::default(),
            base: None,
            theme: modern::Theme::named("Neon"),
        }
    }
    pub fn setup(cfg: &Config) -> Self {
        let mut picker = Self::new(cfg);
        picker.setup = true;
        #[cfg(target_os = "android")]
        picker.enter(Page::Storage);
        #[cfg(not(target_os = "android"))]
        picker.enter(Page::Home);
        picker
    }
    fn storage_access(&mut self, granted: bool) {
        if self.page == Page::Storage && granted {
            self.enter(self.after_storage);
        }
    }
    fn title(&self) -> &str {
        match self.page {
            Page::Dashboard => "Vana Client",
            Page::AppUpdate => "App update",
            Page::Preferences => "Settings",
            Page::Library => "Game files",
            Page::Remove | Page::ConfirmDelete => "Remove files",
            Page::Verify => "Verify",
            Page::Files => "Installation",
            Page::Install if overlay::preset(&self.chosen.key()).is_some() => "Install server files",
            Page::Install => "Install CatsEyeXI",
            Page::ConfirmScan { .. } => "Check game files",
            Page::Storage => "Set up Vana",
            Page::Home if self.setup => "Choose a server",
            Page::Home => "Servers",
            Page::Custom => "Custom server",
            Page::Edit => "Edit connection",
            Page::Details => &self.chosen.name,
            Page::Folders => "Choose game files",
            Page::RepoDats => "Startup DATs",
            Page::Manifest => "Server download",
            Page::ConfirmBase => "Square Enix files",
            Page::Review => "Review download",
            Page::Inspect => "File check",
            Page::Busy if self.inspecting => "Verify",
            Page::Busy => "Game files",
        }
    }
    fn enter(&mut self, page: Page) {
        if !matches!(page, Page::Remove | Page::ConfirmDelete | Page::Busy) {
            self.removal = None;
        }
        self.page = page;
        self.states.clear();
        self.meter = Default::default();
        self.resume_update =
            matches!(page, Page::Install | Page::ConfirmBase) && firstrun::ready_to_patch(&self.base_dir());
        if page != Page::Busy {
            self.inspecting = false;
        }
        self.ready_cache = None;
        self.note.clear();
        self.nav = Nav { row: if page == Page::Home { self.home_row } else { 0 }, ..Default::default() };
    }

    // The permission screen and running jobs are transient. Back skips them, even on a retry.
    fn go(&mut self, page: Page) {
        if self.page != page && !matches!(self.page, Page::Storage | Page::Busy) {
            self.history.push((self.page, self.nav.row));
        }
        self.enter(page);
    }

    fn open_storage(&mut self, destination: Page) {
        self.after_storage = destination;
        self.go(Page::Storage);
    }

    fn previous(&mut self) -> Action {
        if let Some((page, row)) = self.history.pop() {
            self.enter(page);
            self.nav.row = row;
            self.nav.moved = true;
            self.opening = true;
            Action::Stay
        } else {
            Action::Close
        }
    }

    fn back(&mut self) -> Action {
        match self.page {
            Page::Busy => return Action::Stay,
            Page::Folders
                if self.cwd != folder_pick::storage_root() && self.cwd.starts_with(folder_pick::storage_root()) =>
            {
                self.cwd = folder_pick::go_up(&self.cwd);
                self.enter(Page::Folders);
            }
            _ => return self.previous(),
        }
        Action::Stay
    }

    fn folder_for(cfg: &Config, p: &ServerProfile) -> Option<PathBuf> {
        if cfg.server_files_needed.contains(&p.key()) {
            let dir = profile_root(p).join("SquareEnix");
            if horizon::pending(&dir) {
                return Some(dir);
            }
            return None;
        }
        if p.host == RETAIL {
            let base = status::base_for(p);
            if !firstrun::install_complete(&cfg.main_ffxi_dir()) && base.is_dir() {
                return Some(base);
            }
            return horizon::check_owner(&cfg.game_dir, RETAIL).ok().map(|_| cfg.game_dir.clone());
        }
        if let Some(dir) = cfg.server_game_dirs.get(&p.key()) {
            return Some(dir.clone());
        }
        let managed = profile_root(p).join("SquareEnix");
        if horizon::installed_source(&managed).is_some() {
            return Some(managed);
        }
        if guide(&p.host).is_none() && status::base_for(p).is_dir() {
            return Some(status::base_for(p));
        }
        if p.host == HORIZON && horizon::installed_source(&cfg.game_dir).as_deref() == Some("") {
            return Some(cfg.game_dir.clone());
        }
        if p.key() == HORIZON {
            let legacy = folder_pick::storage_root().join("Game/HorizonXI-Vana/SquareEnix");
            if horizon::installed_source(&legacy).as_deref() == Some("") {
                return Some(legacy);
            }
        }
        if cfg.installed && ServerProfile::from_config(cfg).key() == p.key() {
            let dir = cfg.ffxi_dir().parent()?.to_owned();
            horizon::check_owner(&dir, &p.host).ok()?;
            return Some(dir);
        }
        None
    }
    fn dir(&self, cfg: &Config) -> Option<PathBuf> {
        Self::folder_for(cfg, &self.chosen)
    }
    fn base_dir(&self) -> PathBuf {
        let base = status::base_for(&self.chosen);
        if self.chosen.key() == distribution::CAT && !base.exists() {
            let old = folder_pick::storage_root().join("Game/Vana/Bases").join(config::OLD_CATSEYE);
            if old.is_dir() {
                return old;
            }
        }
        base
    }
    fn select(&mut self, folder: &Path) -> Action {
        match checked_folder(folder, &self.chosen) {
            Ok(dir) => Action::Use(self.chosen.clone(), dir, None),
            Err(e) => {
                self.note = e;
                Action::Stay
            }
        }
    }
    fn inspect_folder(&mut self, folder: &Path) {
        self.inspecting = true;
        let p = self.chosen.clone();
        let folder = folder.to_owned();
        self.progress = Default::default();
        let progress = self.progress.clone();
        self.go(Page::Busy);
        self.worker = Some(std::thread::spawn(move || {
            let dir = checked_folder(&folder, &p).map_err(anyhow::Error::msg)?;
            Ok(Finished::Inspected(inspect(&dir, &progress)?))
        }));
    }
    fn fetch_base(&mut self) {
        let dir = self.base_dir();
        self.progress = Default::default();
        let progress = Arc::new(crate::install::Progress::default());
        if self.resume_update {
            progress.begin(crate::install::BaseStep::Update, "Checking saved updates", 0);
        }
        self.base = Some(progress.clone());
        self.go(Page::Busy);
        self.worker = Some(self.monitor().spawn(move || {
            anyhow::ensure!(
                !dir.is_symlink() && !horizon::managed(&dir.join("FINAL FANTASY XI")),
                "Use a separate folder."
            );
            if dir.exists() && !firstrun::interrupted_install(&dir) {
                anyhow::ensure!(
                    std::fs::read_dir(&dir)?.next().is_none(),
                    "Folder occupied. Choose existing files instead."
                );
            }
            firstrun::run(&dir, &progress)?;
            Ok(Finished::Ready(dir))
        }));
    }

    fn catseye_update_root(&self, cfg: &Config) -> PathBuf {
        // Keep updates with the managed installation chosen in Game files.
        // Unmanaged imports can supply files but must never become write targets.
        if let Some(dir) = cfg.server_game_dirs.get(&self.chosen.key())
            && dir.ends_with("SquareEnix")
            && horizon::installed_source(dir).as_deref() == Some("catseye:main")
            && horizon::check_owner(dir, distribution::CAT).is_ok()
            && let Some(root) = dir.parent()
        {
            return root.to_owned();
        }
        let storage = folder_pick::storage_root();
        let legacy = storage.join("Game/Vana/Servers").join(config::OLD_CATSEYE);
        let current = profile_root(&self.chosen);
        if !current.exists() && legacy.exists() { legacy } else { current }
    }

    fn reuse_sources(cfg: &Config, target: &Path, base: &Path, storage: &Path) -> Vec<PathBuf> {
        // Prefer library references over copying from a flat installation. Include
        // registered folders and completed profiles even after reinstalling Vana.
        let mut candidates = Vec::new();
        let mut add = |dir: PathBuf| {
            let game = dir.join("FINAL FANTASY XI");
            if game != target
                && !candidates.contains(&game)
                && !dir.is_symlink()
                && !game.is_symlink()
                && !horizon::incomplete(&game)
                && firstrun::install_complete(&game)
            {
                candidates.push(game);
            }
        };
        for dir in cfg.server_game_dirs.values() {
            add(dir.clone());
        }
        for (folder, nested) in [("Library/profiles", true), ("Servers", true), ("Bases", false)] {
            let parent = storage.join("Game/Vana").join(folder);
            if parent.is_symlink() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(parent) else { continue };
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) && !entry.file_name().to_string_lossy().starts_with('.')
                {
                    add(if nested { entry.path().join("SquareEnix") } else { entry.path() });
                }
            }
        }
        add(cfg.game_dir.clone());
        add(storage.join("Game/HorizonXI-Vana/SquareEnix"));
        add(storage.join("Game/FFXI-ready/Program Files/PlayOnline/SquareEnix"));
        add(base.to_owned());
        candidates.sort_by_key(|game| !game.ancestors().nth(2).is_some_and(library::is_profile));
        candidates
    }

    fn begin_update_check(&mut self) {
        self.progress = Default::default();
        self.progress.report(horizon::Step::Checking, 0, 0, "Checking for updates…".into());
    }

    fn begin_catseye(&mut self, check: bool) {
        if check {
            self.begin_update_check();
        } else {
            self.progress = Default::default();
            self.progress.report(horizon::Step::Manifest, 0, 0, "Checking CatsEyeXI updates".into());
        }
    }

    fn install_catseye(&mut self, cfg: &Config, dest: Option<PathBuf>, request: Request) {
        let root = dest.unwrap_or_else(|| self.catseye_update_root(cfg));
        let base = self.base_dir();
        let target = root.join("SquareEnix/FINAL FANTASY XI");
        let sources = Self::reuse_sources(cfg, &target, &base, &folder_pick::storage_root());
        let can_bootstrap = !base.is_symlink()
            && (!base.exists()
                || firstrun::interrupted_install(&base)
                || std::fs::read_dir(&base).is_ok_and(|mut d| d.next().is_none()));
        let installed = horizon::installed_source(&root.join("SquareEnix")).as_deref() == Some("catseye:main")
            && target.join("VTABLE.DAT").is_file();
        self.begin_catseye(installed && request != Request::Repair);
        let progress = self.progress.clone();
        let base_progress = Arc::new(crate::install::Progress::default());
        if can_bootstrap {
            progress.deferred_base.store(installed || !sources.is_empty(), std::sync::atomic::Ordering::Relaxed);
            self.base = Some(base_progress.clone())
        }
        self.go(Page::Busy);
        self.worker = Some(self.monitor().spawn(move || {
            let install_base = || {
                progress.check()?;
                progress.deferred_base.store(false, std::sync::atomic::Ordering::Relaxed);
                if firstrun::ready_to_patch(&base) {
                    base_progress.begin(crate::install::BaseStep::Update, "Checking saved updates", 0);
                }
                progress.report(horizon::Step::Idle, 0, 0, String::new());
                anyhow::ensure!(
                    !base.is_symlink()
                        && (!base.exists()
                            || firstrun::interrupted_install(&base)
                            || std::fs::read_dir(&base)?.next().is_none()),
                    "Base folder already contains other files."
                );
                firstrun::run(&base, &base_progress)?;
                Ok(base.join("FINAL FANTASY XI"))
            };
            let result = distribution::catseye(
                &root,
                sources,
                &progress,
                request != Request::Repair,
                can_bootstrap.then_some(install_base),
                installed,
            );
            if result.as_ref().is_err_and(|e| e.is::<distribution::VerificationRequired>()) {
                return Ok(Finished::ConfirmScan { play: request == Request::Play });
            }
            let (folder, changed) = result?;
            if request == Request::Play { Ok(Finished::Play(changed)) } else { Ok(Finished::Ready(folder)) }
        }));
    }
    pub fn show(&mut self, ctx: &egui::Context, cfg: &Config) -> Action {
        if self.art.is_none() {
            self.art = dashboard::art(ctx)
        }
        #[cfg(target_os = "android")]
        if self.page == Page::Dashboard
            && !self.checked_bases
            && crate::android_fs::poll_all_files_access() == Some(true)
        {
            self.share_existing_bases(&folder_pick::storage_root());
        }
        let before = self.page;
        let result = if self.page == Page::Dashboard { self.home(ctx, cfg) } else { self.subpage(ctx, cfg) };
        // The dashboard has the new profile list after setup. An update on Play
        // goes straight into the game, so start its cache worker before leaving.
        if matches!(result, Action::PlayUpdated)
            || (before == Page::Dashboard
                && self.page == Page::Dashboard
                && cfg.installed
                && matches!(result, Action::Stay))
        {
            self.update_sizes(ctx, cfg);
        }
        if before != self.page {
            ctx.request_repaint()
        }
        result
    }
    fn subpage(&mut self, ctx: &egui::Context, cfg: &Config) -> Action {
        #[cfg(target_os = "android")]
        if self.page == Page::Storage {
            self.storage_access(crate::android_fs::poll_all_files_access() == Some(true));
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        let back = self.nav.input(ctx);
        if back {
            return self.back();
        }
        if self.opening {
            self.nav.moved = true;
            self.opening = false;
        }
        let page = self.page;
        let result = self.page_ui(ctx, cfg);
        if page == self.page {
            self.nav.count = self.nav.next;
            self.nav.row = self.nav.row.min(self.nav.count.saturating_sub(1));
        } else {
            ctx.request_repaint()
        }
        result
    }
    fn installation(cfg: &Config, p: &ServerProfile) -> Option<(PathBuf, bool)> {
        let dir = Self::folder_for(cfg, p)?;
        let complete =
            firstrun::install_complete(&dir.join("FINAL FANTASY XI")) && horizon::check_owner(&dir, &p.host).is_ok();
        (complete || cfg.server_game_dirs.contains_key(&p.key())).then_some((dir, complete))
    }

    fn update_sizes(&mut self, ctx: &egui::Context, cfg: &Config) {
        self.storage.update(ctx, || {
            self.private
                .iter()
                .chain(&self.retired)
                .chain(std::iter::once(&self.retail))
                .filter_map(|p| Self::installation(cfg, p).map(|(dir, _)| (p.key(), dir)))
                .collect()
        });
    }

    fn content(&mut self, ui: &mut Ui, u: f32, cfg: &Config) -> Action {
        match self.page {
            Page::Remove | Page::ConfirmDelete => return self.remove_page(ui, u, cfg),
            Page::Dashboard => unreachable!(),
            Page::AppUpdate => {
                if self.app_update.page(ui, u) {
                    return self.back();
                }
            }
            Page::Library | Page::Verify => {
                let verify = self.page == Page::Verify;
                let active = ServerProfile::from_config(cfg).key();
                let mut found = false;
                for p in self
                    .private
                    .iter()
                    .chain(std::iter::once(&self.retail))
                    .chain(self.retired.iter().filter(|_| !verify))
                {
                    let Some((dir, complete)) = Self::installation(cfg, p) else { continue };
                    found = true;
                    let status = if p.host == config::RETIRED_HOST {
                        "Storage only"
                    } else if !complete {
                        "Needs files"
                    } else if p.key().eq_ignore_ascii_case(&active) {
                        "Selected"
                    } else {
                        "Installed"
                    };
                    let detail = if verify { None } else { self.storage.detail(&p.key()) };
                    let subtitle =
                        format!("{status}   /   {}", detail.unwrap_or_else(|| horizon::installation_label(&dir)));
                    if self.nav.button(ui, u, &p.name, &subtitle) {
                        self.chosen = p.clone();
                        self.source.clear();
                        self.import_profile = false;
                        if p.host == config::RETIRED_HOST {
                            self.start_removal(cfg);
                        } else if verify && complete {
                            self.inspect_folder(&dir)
                        } else {
                            self.go(Page::Files)
                        }
                        return Action::Stay;
                    }
                }
                if !found {
                    ui.label(RichText::new("No game files set up yet").size(20. * u).color(C::WHITE));
                    ui.label("Choose a server to install its files or link a folder already on this device.");
                    ui.add_space(8. * u);
                }
                if !verify || !found {
                    if self.nav.button(
                        ui,
                        u,
                        if found { "Add installation" } else { "Set up game files" },
                        "Choose a server, download or import",
                    ) {
                        self.go(Page::Home);
                    }
                }
                if self.launcher && !verify {
                    self.base_button(ui, u, cfg);
                }
                if !verify && self.storage.ready() && self.nav.button(ui, u, "Refresh sizes", "") {
                    self.storage.refresh();
                }
            }
            Page::Preferences => {
                for (label, key, on) in [
                    ("Automatic updates", "automatic_updates", cfg.automatic_updates),
                    ("Opening movie", "0022", cfg.tool("0022") != 0),
                    ("Game sound", "0007", cfg.tool("0007") != 0),
                    ("Modern interface", "modern", cfg.modern_ui),
                    #[cfg(target_os = "android")]
                    ("LoTekkie’s Tools", "tools", cfg.lotekkie_tools),
                ] {
                    let detail = if key == "automatic_updates" { "Check the selected server before play" } else { "" };
                    if self.nav.row_button(ui, u, label, detail, Some(on)) {
                        return Action::Toggle(key);
                    }
                }
                if self.nav.button(ui, u, "Advanced setup", "Manual installation and recovery") {
                    return Action::Manual;
                }
            }
            Page::ConfirmScan { play } => {
                let root = self.catseye_update_root(cfg);
                let pending = horizon::pending(&root.join("SquareEnix"));
                ui.label(if pending {
                    "The last update stopped before it finished."
                } else {
                    "Vana could not match this installation to a saved file list."
                });
                ui.label("A full check reads all installed files once. Only missing or changed files download.");
                let label = if pending { "Verify and resume" } else { "Verify and update" };
                if self.nav.button(ui, u, label, "Full file check") {
                    self.install_catseye(cfg, Some(root), Request::Repair);
                    return Action::Stay;
                }
                if play
                    && !pending
                    && self.ready(cfg)
                    && self.nav.button(ui, u, "Play installed version", "Skip this update")
                {
                    return Action::Play;
                }
                if self.nav.button(ui, u, "Cancel", "") {
                    return self.back();
                }
            }
            Page::Install if overlay::preset(&self.chosen.key()).is_some() => {
                let label = format!("Install {}", self.chosen.name);
                ui.label("Reuse the Square Enix base or download it first. Allow 35 GB for a new installation.");
                ui.label("Server DATs are a fixed release. Your other installations stay separate.");
                if self.nav.button(ui, u, &label, "Apply server DATs") {
                    self.install_overlay(overlay::preset(&self.chosen.key()).unwrap());
                }
            }
            Page::Install => {
                let existing = self.catseye_update_root(cfg).join("SquareEnix");
                let managed = horizon::installed_source(&existing).as_deref() == Some("catseye:main");
                let label = if managed {
                    ui.label("Compare file lists and download only changes.");
                    if horizon::pending(&existing) { "Resume CatsEyeXI setup" } else { "Check for updates" }
                } else if self.resume_update {
                    ui.label(
                        "The base game is installed. Vana will check saved updates and fetch the remaining files.",
                    );
                    "Resume CatsEyeXI setup"
                } else {
                    ui.label("Reuse matching game files and download CatsEyeXI changes. If needed, the original game will download first. Allow 35 GB for a fresh setup.");
                    "Install or update CatsEyeXI"
                };
                ui.label("Your other servers keep their own files.");
                if self.nav.button(
                    ui,
                    u,
                    label,
                    if managed { "Keep existing files" } else { "Use a separate game folder" },
                ) {
                    self.install_catseye(cfg, None, Request::Install);
                    return Action::Stay;
                }
            }
            Page::Storage => {
                ui.label(
                    RichText::new("Install and play on this device").size(18. * u).color(self.theme.color("text")),
                );
                ui.label("Vana uses All files access to save and read game files in shared storage. Grant access in Android settings, then come back here.");
                ui.add_space(6. * u);
                if self.nav.button(ui, u, "Open Android settings", "Allow All files access for Vana") {
                    #[cfg(target_os = "android")]
                    crate::android_fs::request_all_files_access();
                }
                ui.add_space(6. * u);
                ui.label("Vana will return to the page you selected when access is granted.");
            }
            Page::Home => {
                self.import_profile = false;
                if self.states.is_empty() {
                    self.states = std::iter::once(&self.retail)
                        .chain(&self.private)
                        .map(|p| FileState::for_profile(cfg, p))
                        .collect();
                }
                if self.nav.row(ui, u, "Retail", "", None, Some(self.states[0])) {
                    self.home_row = self.nav.row;
                    self.chosen = self.retail.clone();
                    self.source.clear();
                    self.go(Page::Details);
                    return Action::Stay;
                }
                if self.nav.button(ui, u, "Custom server", "") {
                    self.form = Form::connection(&preset("", ""));
                    self.home_row = self.nav.row;
                    self.go(Page::Custom);
                    return Action::Stay;
                }
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24. * u), egui::Sense::hover());
                let heading = ui.painter().text(
                    line.left_center(),
                    Align2::LEFT_CENTER,
                    "Private servers",
                    FontId::proportional(15. * u),
                    dashboard::SKY,
                );
                ui.painter().line_segment(
                    [heading.right_center() + vec2(12. * u, 0.), line.right_center()],
                    Stroke::new(u, C::from_rgb(46, 67, 91)),
                );
                for (i, p) in self.private.iter().enumerate() {
                    let detail = if guide(&p.host).is_some() && !cfg.server_connections.contains_key(&p.key()) {
                        ""
                    } else {
                        &cfg.connection(p).host
                    };
                    if self.nav.row(ui, u, &p.name, detail, None, Some(self.states[i + 1])) {
                        self.home_row = self.nav.row;
                        self.chosen = p.clone();
                        self.form.repo = config::ServerCatalogues::load()
                            .get(&config::server_catalogue_key_login(&p.host, p.auth))
                            .map(|e| e.repo.clone())
                            .unwrap_or_default();
                        self.source.clear();
                        self.go(Page::Details);
                        return Action::Stay;
                    }
                }
            }
            Page::Custom => {
                let form = &mut self.form;
                self.nav.text(ui, u, "Host or IPv4 address", &mut form.host, 253);
                self.nav.text(ui, u, "Server name (optional)", &mut form.name, 32);
                self.nav.text(ui, u, "Mods / DATs repo (optional)", &mut form.repo, 253);
                if self.nav.button(ui, u, if form.advanced { "Hide ports" } else { "Advanced ports" }, "") {
                    form.advanced = !form.advanced;
                }
                if form.advanced {
                    for (s, label) in form.ports.iter_mut().zip(["Login", "Data", "View"]) {
                        self.nav.text(ui, u, label, s, 5);
                    }
                }
                let valid = form.profile().map(|p| {
                    let key = p.key();
                    self.private.iter().find(|e| e.key() == key || cfg.connection(e).key() == key).cloned().unwrap_or(p)
                });
                let blocked = valid.as_ref().ok().and_then(|p| cfg.login_adapter_for(p).err());
                // Reserve the same line as the host changes between incomplete and
                // valid. Otherwise actions jump up and down with every dot typed.
                ui.label(match &valid {
                    Err(e) => RichText::new(e).color(dashboard::GOLD),
                    Ok(_) => match blocked {
                        Some(reason) => RichText::new(reason).color(dashboard::GOLD),
                        None => RichText::new("Choose an installation method to finish setup.").color(dashboard::MUTE),
                    },
                });
                let repo = form.repo.trim().to_owned();
                let (choose_install, select_dats, try_now) = ui
                    .add_enabled_ui(valid.is_ok(), |ui| {
                        let choose_install = blocked.is_none()
                            && self.nav.button(
                                ui,
                                u,
                                "Choose installation method",
                                "Torrent, retail download, server URL, or existing install",
                            );
                        let select_dats = !repo.is_empty()
                            && self.nav.button(ui, u, "Select startup DATs", "Choose DAT packs from the repository");
                        let try_now = blocked.is_none()
                            && self.nav.button(ui, u, "Try this server", "Use installed files and continue to login");
                        (choose_install, select_dats, try_now)
                    })
                    .inner;
                if (choose_install || select_dats || try_now)
                    && let Ok(p) = valid
                {
                    if !repo.is_empty() {
                        save_server_repo(&p.host, p.auth, &repo);
                    }
                    self.chosen = p.clone();
                    self.source.clear();
                    if select_dats {
                        self.start_repo_dats(cfg, p.key(), config::server_catalogue_key_login(&p.host, p.auth));
                        self.go(Page::RepoDats);
                        return Action::Stay;
                    }
                    if try_now && let Some(dir) = self.try_folder(cfg) {
                        return self.select(&dir);
                    }
                    self.go(Page::Files);
                    if try_now {
                        self.note =
                            "No compatible installation found. Choose an installation method to continue.".into();
                    }
                    return Action::Stay;
                }
                if self.nav.button(ui, u, "Add from URL", "Use a server owner’s HTTPS profile") {
                    self.import_profile = true;
                    self.source.clear();
                    self.go(Page::Manifest);
                    return Action::Stay;
                }
            }
            Page::Edit => {
                let p = &self.chosen;
                ui.label(format!(
                    "Only the login address changes. {} keeps its installed files and update source.",
                    p.name
                ));
                self.nav.text(ui, u, "Host or IPv4 address", &mut self.form.host, 253);
                if self.nav.button(ui, u, if self.form.advanced { "Hide ports" } else { "Advanced ports" }, "") {
                    self.form.advanced = !self.form.advanced;
                }
                if self.form.advanced {
                    for (port, label) in self.form.ports.iter_mut().zip(["Login", "Data", "View"]) {
                        self.nav.text(ui, u, label, port, 5);
                    }
                }
                let valid = self.form.profile().and_then(|addr| {
                    if self.private.iter().any(|other| {
                        other.key() != p.key()
                            && (other.key() == addr.key() || cfg.connection(other).key() == addr.key())
                    }) {
                        Err("That connection already belongs to another server.".to_owned())
                    } else {
                        cfg.resolve_login(p, &addr.host).map_err(str::to_owned)?;
                        Ok(addr)
                    }
                });
                ui.label(match &valid {
                    Err(e) => RichText::new(e).color(dashboard::GOLD),
                    Ok(_) => RichText::new("Sign in separately for a different address.").color(dashboard::MUTE),
                });
                let save = ui.add_enabled_ui(valid.is_ok(), |ui| self.nav.button(ui, u, "Save and use", "")).inner;
                if save && let Ok(addr) = valid {
                    if let Some(dir) = self.dir(cfg) {
                        match checked_folder(&dir, p) {
                            Ok(folder) => return Action::Use(p.clone(), folder, Some(addr)),
                            Err(error) => self.note = error,
                        }
                    } else {
                        self.note = "Choose game files first.".into();
                    }
                }
                if self.nav.button(ui, u, "Restore default", &p.host) {
                    self.form = Form::connection(p);
                    self.note.clear();
                }
            }
            Page::Details => {
                let dir = self.dir(cfg);
                let p = &self.chosen;
                let retail = p.host == RETAIL;
                let login = cfg.connection(p);
                ui.label(
                    RichText::new(if retail { "PlayOnline".to_owned() } else { login.host.clone() })
                        .size(18. * u)
                        .color(dashboard::SKY),
                );
                if !retail {
                    ui.label(format!("Login {}     Data {}     View {}", login.auth, login.data, login.view));
                }
                ui.add_space(5. * u);
                let adapter = cfg.login_adapter_for(p);
                let signup = signup(&p.key()).filter(|_| login.host == p.host && adapter.is_ok());
                if let Err(message) = adapter {
                    ui.colored_label(dashboard::GOLD, message);
                }
                let ready = dir.as_deref().is_some_and(|dir| checked_folder(dir, p).is_ok());
                if !ready && self.download_button(ui, u, cfg, dir.as_deref(), true) {
                    return Action::Stay;
                }
                let p = &self.chosen;
                if let Some(ref dir) = dir
                    && ready
                    && adapter.is_ok()
                    && self.nav.button(ui, u, "Use this server", "")
                {
                    return self.select(dir);
                }
                let files = if ready {
                    "Manage game files"
                } else if matches!(
                    p.key().as_str(),
                    HORIZON | distribution::CAT | horizon::DREAMS | overlay::PHOENIX | overlay::SUPERNOVA
                ) {
                    "Other setup options"
                } else {
                    "Set up game files"
                };
                if self.nav.button(ui, u, files, "") {
                    self.go(Page::Files);
                    return Action::Stay;
                }
                if ready && !retail && self.nav.button(ui, u, "Edit connection", "Change the login host or ports") {
                    self.form = Form::connection(cfg.connection(p));
                    self.go(Page::Edit);
                    return Action::Stay;
                }
                if !retail {
                    let profile_key = self.chosen.key();
                    let cat_key = config::server_catalogue_key_login(&self.chosen.host, self.chosen.auth);
                    self.nav.text(ui, u, "Mods / DATs repo (optional)", &mut self.form.repo, 253);
                    let repo = self.form.repo.trim().to_owned();
                    if self.nav.button(
                        ui,
                        u,
                        "Select startup DATs",
                        if repo.is_empty() { "Enter a repository above first" } else { "Choose DATs from repo" },
                    ) && !repo.is_empty()
                    {
                        save_server_repo(&self.chosen.host, self.chosen.auth, &repo);
                        self.start_repo_dats(cfg, profile_key, cat_key);
                        self.go(Page::RepoDats);
                        return Action::Stay;
                    }
                }
                if let Some((msg, url)) = guide(&self.chosen.host) {
                    ui.label(msg);
                    if let Some(help) = signup {
                        ui.label(help);
                    }
                    if self.nav.button(ui, u, "Setup guide", url) {
                        #[cfg(target_os = "android")]
                        crate::android_fs::open_url(url);
                        #[cfg(not(target_os = "android"))]
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
                if !retail && self.nav.button(ui, u, "Remove server", "Delete this server profile") {
                    return self.remove_server(cfg, dir.as_ref());
                }
            }
            Page::RepoDats => {
                return self.repo_dats_page(ui, u, cfg);
            }
            Page::Files => {
                let dir = self.dir(cfg);
                let p = &self.chosen;
                let host = p.host.as_str();
                let retail = host == RETAIL;
                let info = (p.auth == 54231 && p.data == 54230 && p.view == 54001).then(|| guide(host)).flatten();
                if let Some(d) = dir.as_deref().filter(|d| d.join("FINAL FANTASY XI").is_dir()) {
                    ui.label(RichText::new(horizon::installation_label(d)).size(17. * u).color(dashboard::SKY));
                    ui.label(d.display().to_string());
                } else if let Some((msg, _)) = info {
                    ui.label(msg);
                }
                if let Some(d) = &dir
                    && d.join("FINAL FANTASY XI/VTABLE.DAT").is_file()
                {
                    if self.nav.button(ui, u, "Check game files", "") {
                        self.inspect_folder(d);
                        return Action::Stay;
                    }
                }
                if self.download_button(ui, u, cfg, dir.as_deref(), false) {
                    return Action::Stay;
                }
                if !retail
                    && self.chosen.key() != HORIZON
                    && self.nav.button(ui, u, "Install via torrent", "Download from a torrent or magnet profile URL")
                {
                    self.import_profile = false;
                    self.go(Page::Manifest);
                    return Action::Stay;
                }
                if self.nav.button(ui, u, "Choose existing folder", "Use a complete installation on this device") {
                    self.cwd = folder_pick::storage_root();
                    self.go(Page::Folders);
                    return Action::Stay;
                }
                if self.nav.button(
                    ui,
                    u,
                    "Download Square Enix files",
                    "Install and patch the base game from Square Enix",
                ) {
                    self.go(Page::ConfirmBase);
                    return Action::Stay;
                }
                if !retail
                    && self.nav.button(ui, u, "Install from server URL", "HTTPS profile supplied by the server owner")
                {
                    self.import_profile = false;
                    self.go(Page::Manifest);
                    return Action::Stay;
                }
                if let Some((_, url)) = info
                    && self.nav.button(ui, u, "Setup guide", url)
                {
                    #[cfg(target_os = "android")]
                    crate::android_fs::open_url(url);
                    #[cfg(not(target_os = "android"))]
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
                if !retail
                    && (dir.as_ref().is_some_and(|d| d.join("FINAL FANTASY XI").is_dir())
                        || cfg.server_profiles.contains_key(&self.chosen.key()))
                    && self.nav.button(ui, u, "Remove server", "Review files and remove this server")
                {
                    return self.remove_server(cfg, dir.as_ref());
                }
            }
            Page::Folders => {
                ui.label(self.cwd.display().to_string());
                if self.nav.button(ui, u, "Use this folder", "") {
                    self.inspect_folder(&self.cwd.clone());
                    return Action::Stay;
                }
                if self.nav.button(ui, u, "Up one level", "") {
                    self.cwd = folder_pick::go_up(&self.cwd);
                    self.go(Page::Folders);
                    return Action::Stay;
                }
                match folder_pick::dir_listing(&self.cwd) {
                    folder_pick::DirListing::Loading => {
                        ui.spinner();
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    folder_pick::DirListing::Ready(dirs) => {
                        for path in dirs.iter() {
                            if self.nav.button(ui, u, &path.file_name().unwrap_or_default().to_string_lossy(), "") {
                                self.cwd = path.clone();
                                self.go(Page::Folders);
                                return Action::Stay;
                            }
                        }
                    }
                }
            }
            Page::Manifest => {
                self.nav.text(ui, u, "Server profile URL (HTTPS JSON)", &mut self.source, 1024);
                ui.label("Use a public URL from a trusted server. The URL is saved with the files. Never include passwords or tokens.");
                if self.nav.button(ui, u, "Check download", "") {
                    let src = self.source.trim().to_owned();
                    if !src.starts_with("https://") || src.contains('@') || src.contains('?') || src.contains('#') {
                        self.note = "Use an HTTPS URL without credentials, query or fragment.".into();
                    } else if self.import_profile {
                        let root = profiles();
                        self.progress = Default::default();
                        self.go(Page::Busy);
                        self.worker = Some(std::thread::spawn(move || {
                            let (p, plan) = horizon::from_url(root, &src)?;
                            Ok(Finished::Profile(p, plan))
                        }));
                    } else {
                        self.check(profile_root(&self.chosen), src, Request::Review, Vec::new());
                    }
                }
            }
            Page::ConfirmBase => {
                let label = if self.resume_update {
                    ui.label(
                        "The base game is installed. Vana will check saved updates and fetch the remaining files.",
                    );
                    "Resume game update"
                } else {
                    ui.label("This downloads the standard game into a new folder. A custom server may need additional patches.");
                    "Download and install"
                };
                ui.label(self.base_dir().display().to_string());
                if self.nav.button(ui, u, label, "") {
                    self.fetch_base();
                }
            }
            Page::Review => {
                let plan = self.plan.as_ref().unwrap();
                let dir = plan.folder();
                ui.label(format!("{}  /  {}", self.chosen.name, self.chosen.host));
                ui.label(dir.display().to_string());
                if !plan.catalogue().is_empty() {
                    ui.label(format!("Optional catalogue: {}", plan.catalogue()));
                }
                if let Some(summary) = plan.update() {
                    ui.label(summary);
                    if plan.is_repair() {
                        ui.label("Repair requires downloading the game packages again.");
                    }
                    if self.chosen.host == HORIZON {
                        ui.label("Allow 30 GB for a fresh install. BitTorrent peers can see your IP. Uploads are off.");
                    } else if self.chosen.host == horizon::DREAMS {
                        ui.label("Allow about 25 GB for a new installation.");
                    }
                    ui.label("All packages download first. Vana removes them after verification.");
                    if !cfg!(target_os = "android") && plan.is_torrent() {
                        ui.label("Torrent installs are not supported on desktop yet.");
                    } else if self.nav.button(ui, u, "Download and install", "") {
                        let plan = self.plan.take().unwrap();
                        let progress = self.progress.clone();
                        // A new job gets a new meter, shared with the installer.
                        self.enter(Page::Busy);
                        self.worker = Some(self.monitor().spawn(move || {
                            let plan = horizon::install(plan, &progress)?;
                            Ok(Finished::Ready(plan.folder()))
                        }));
                    }
                } else if self.nav.button(ui, u, "Use these files", "Up to date") {
                    return self.select(&dir);
                }
            }
            Page::Inspect => {
                let report = self.inspection.as_ref().unwrap();
                ui.label(report.dir.display().to_string());
                ui.label(format!(
                    "{} DAT IDs   /   {} of {} files present",
                    report.mapped, report.present, report.total
                ));
                if report.present != report.total {
                    let count = report.total - report.present;
                    let unit = if count == 1 { "file" } else { "files" };
                    ui.colored_label(C::LIGHT_RED, format!("{count} {unit} missing or empty."));
                }
                ui.label(report.commands.as_ref().err().map(String::as_str).unwrap_or("Basic commands recognized"));
                ui.label(if report.emotes { "English emote file found" } else { "English emote file not found" });
                if !matches!(self.history.last(), Some((Page::Folders, _))) {
                    if (report.present != report.total || self.chosen.key() == distribution::CAT)
                        && Provider::registered(&self.chosen, &report.dir).is_some()
                    {
                        let dir = report.dir.clone();
                        if self.download_button(ui, u, cfg, Some(&dir), true) {
                            return Action::Stay;
                        }
                    }
                    if self.nav.button(ui, u, "Done", "") {
                        return self.back();
                    }
                    return Action::Stay;
                }
                if report.present > 0
                    && self.nav.button(
                        ui,
                        u,
                        if report.present != report.total || report.commands.is_err() {
                            "Use anyway"
                        } else {
                            "Use these files"
                        },
                        &self.chosen.name,
                    )
                {
                    return self.select(&report.dir.clone());
                }
            }
            Page::Busy => {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
                if let Some(step) = self.install_status() {
                    step.draw(ui, u);
                    if step.can_stop && self.nav.button(ui, u, "Stop", "") {
                        self.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                } else {
                    let msg = self.progress.message.lock().unwrap().clone();
                    ui.label(if msg.is_empty() { "Checking files…" } else { &msg });
                    if !msg.is_empty() && self.removal.is_none() && self.nav.button(ui, u, "Stop", "") {
                        self.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                if self.worker.as_ref().is_some_and(|h| h.is_finished()) {
                    let last_step = self.install_status().map(|s| s.label());
                    self.base = None;
                    let result = self
                        .worker
                        .take()
                        .unwrap()
                        .join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Installation stopped.")));
                    match result {
                        Ok(Finished::BasesShared) => {
                            self.storage = Default::default();
                            return self.previous();
                        }
                        Ok(Finished::ConfirmScan { play }) => self.go(Page::ConfirmScan { play }),
                        Ok(Finished::Removed(profiles)) => return Action::Removed(profiles),
                        Ok(Finished::Profile(p, plan)) => {
                            self.chosen = p;
                            self.plan = Some(plan);
                            self.go(Page::Review);
                        }
                        Ok(Finished::Play(reloaded)) => {
                            return if reloaded { Action::PlayUpdated } else { Action::Play };
                        }
                        Ok(Finished::Review(plan)) => {
                            self.plan = Some(plan);
                            self.go(Page::Review);
                        }
                        Ok(Finished::Inspected(report)) => {
                            self.inspection = Some(report);
                            self.go(Page::Inspect);
                        }
                        Ok(Finished::Ready(dir)) => {
                            let _ = self.previous();
                            return self.select(&dir);
                        }
                        Err(e) => {
                            let _ = self.previous();
                            self.note = if self.removal.is_some() {
                                format!("Removal stopped. {e:#}")
                            } else {
                                last_step.map_or_else(
                                    || format!("{e:#}"),
                                    |name| format!("{name} stopped. {e:#}  Retry to check saved files."),
                                )
                            };
                        }
                    }
                }
            }
        }
        Action::Stay
    }
}

pub(super) fn checked_folder(folder: &Path, p: &ServerProfile) -> Result<PathBuf, String> {
    let dir = firstrun::existing(folder).map_err(|e| format!("{e:#}"))?;
    if horizon::incomplete(&dir.join("FINAL FANTASY XI")) {
        return Err("Finish the server update first.".into());
    }
    if let Some(file) = config::game_files_missing(&dir.join("FINAL FANTASY XI")) {
        return Err(format!("Missing {file}. Pick a complete installation."));
    }
    horizon::check_owner(&dir, &p.host)?;
    if let Some(root) = dir.parent().filter(|r| library::is_profile(r)) {
        let key = p.key().replace(':', "_");
        let old_cat = key == distribution::CAT
            && root.ends_with(config::OLD_CATSEYE)
            && horizon::installed_source(&dir).as_deref() == Some("catseye:main");
        if !root.ends_with(&key) && !root.ends_with(format!("{key}_local")) && !old_cat {
            return Err("That library copy belongs to another connection.".into());
        }
    }
    Ok(dir)
}

fn save_server_repo(host: &str, auth: u16, repo: &str) {
    let key = config::server_catalogue_key_login(host, auth);
    let mut catalogues = config::ServerCatalogues::load();
    let mut entry = catalogues.get(&key).cloned().unwrap_or_default();
    entry.repo = repo.trim().to_owned();
    catalogues.set(&key, entry);
    if let Err(e) = catalogues.save() {
        log::warn!("saving server catalogues: {e:#}");
    }
    super::catalogue::clear_server_cache_for_keys(&[key]);
}

impl Picker {
    fn start_repo_dats(&mut self, cfg: &Config, profile_key: String, cat_key: String) {
        let result: Arc<std::sync::Mutex<Option<Result<Vec<super::catalogue::Entry>, String>>>> =
            Arc::new(std::sync::Mutex::new(None));
        let out = result.clone();
        let k = cat_key.clone();
        std::thread::spawn(move || {
            let res =
                super::catalogue::fetch_from(super::catalogue::Source::Server, super::catalogue::List::Dats, &[k])
                    .map_err(|e| format!("{e:#}"));
            *out.lock().unwrap() = Some(res);
        });
        let _ = cfg;
        self.repo_dats = Some(RepoDatsState::Loading { profile_key, cat_key, slot: result });
    }

    fn repo_dats_page(&mut self, ui: &mut Ui, u: f32, cfg: &Config) -> Action {
        let next = match self.repo_dats.as_ref() {
            Some(RepoDatsState::Loading { profile_key, cat_key, slot }) => {
                slot.lock().unwrap().take().map(|res| match res {
                    Ok(entries) => {
                        let selected = if ServerProfile::from_config(cfg).key() == *profile_key {
                            let lua = crate::modpack::lua_folders();
                            cfg.mods
                                .iter()
                                .filter(|m| m.enabled && !lua.contains(&m.name))
                                .map(|m| m.name.clone())
                                .collect()
                        } else {
                            cfg.profile_dats.get(profile_key).cloned().unwrap_or_default()
                        };
                        RepoDatsState::Ready {
                            profile_key: profile_key.clone(),
                            cat_key: cat_key.clone(),
                            entries,
                            selected,
                            installing: None,
                            install_done: None,
                        }
                    }
                    Err(err) => {
                        RepoDatsState::Error { profile_key: profile_key.clone(), cat_key: cat_key.clone(), err }
                    }
                })
            }
            _ => None,
        };
        if let Some(state) = next {
            self.repo_dats = Some(state);
        }
        match self.repo_dats.as_mut() {
            Some(RepoDatsState::Loading { .. }) => {
                ui.spinner();
                ui.label("Loading DAT packs from repository…");
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            Some(RepoDatsState::Error { profile_key, cat_key, err }) => {
                let (pk, ck) = (profile_key.clone(), cat_key.clone());
                ui.colored_label(dashboard::GOLD, format!("Could not load repository: {err}"));
                if self.nav.button(ui, u, "Retry", "") {
                    self.start_repo_dats(cfg, pk, ck);
                }
            }
            Some(RepoDatsState::Ready { profile_key, cat_key, entries, selected, installing, install_done }) => {
                if let Some(done) = install_done.as_ref().and_then(|s| s.lock().unwrap().take()) {
                    *installing = None;
                    *install_done = None;
                    match done {
                        Ok(_) => {
                            let k = profile_key.clone();
                            let sel = selected.clone();
                            return Action::SaveStartupDats(k, sel);
                        }
                        Err(e) => self.note = format!("DAT install failed: {e}"),
                    }
                }
                if entries.is_empty() {
                    ui.label("No DAT packs listed in this repository.");
                } else {
                    for entry in entries.iter() {
                        let on = selected.contains(&entry.id);
                        if self.nav.row_button(ui, u, &entry.name, &entry.description, Some(on)) {
                            if on {
                                selected.retain(|s| s != &entry.id);
                            } else {
                                selected.push(entry.id.clone());
                            }
                        }
                    }
                }
                if installing.is_some() {
                    ui.spinner();
                    ui.label("Downloading selected DAT packs…");
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                } else if self.nav.button(ui, u, "Save startup DATs", "Enable selected DATs when launching this server")
                {
                    let missing: Vec<_> = entries
                        .iter()
                        .filter(|e| {
                            let folder = super::catalogue::root_of(e);
                            selected.contains(&e.id) && super::catalogue::installed(&folder, &e.id).is_none()
                        })
                        .cloned()
                        .collect();
                    if missing.is_empty() {
                        let k = profile_key.clone();
                        let sel = selected.clone();
                        return Action::SaveStartupDats(k, sel);
                    }
                    let prog = Arc::new(std::sync::atomic::AtomicU32::new(0));
                    let done = Arc::new(std::sync::Mutex::new(None));
                    *installing = Some(prog.clone());
                    *install_done = Some(done.clone());
                    let k = cat_key.clone();
                    std::thread::spawn(move || {
                        let mut res = Ok(String::new());
                        for e in missing {
                            let root = super::catalogue::root_of(&e);
                            if let Err(err) = super::catalogue::install(
                                &e,
                                &root,
                                &prog,
                                super::catalogue::Source::Server,
                                std::slice::from_ref(&k),
                            ) {
                                res = Err(format!("{err:#}"));
                                break;
                            }
                        }
                        *done.lock().unwrap() = Some(res);
                    });
                }
            }
            None => {}
        }
        Action::Stay
    }

    fn remove_server(&mut self, cfg: &Config, dir: Option<&PathBuf>) -> Action {
        if dir.is_some_and(|d| d.join("FINAL FANTASY XI").is_dir() && d.starts_with(folder_pick::storage_root())) {
            self.start_removal(cfg);
            Action::Stay
        } else {
            Action::RemoveServer(self.chosen.clone())
        }
    }

    pub(in crate::client) fn finish_server_removal(&mut self, cfg: &mut Config, p: ServerProfile) {
        let key = p.key();
        if ServerProfile::from_config(cfg).key() == key {
            cfg.select_retail();
        }
        cfg.server_profiles.remove(&key);
        cfg.server_connections.remove(&key);
        cfg.server_game_dirs.remove(&key);
        cfg.server_login_adapters.remove(&key);
        cfg.profile_dats.remove(&key);
        cfg.server_files_needed.remove(&key);
        let default_ports = key == p.host;
        cfg.logins.retain(|l| !(l.profile == key || (l.profile.is_empty() && default_ports && l.server == p.host)));
        let mut catalogues = config::ServerCatalogues::load();
        catalogues.clear(&config::server_catalogue_key_login(&p.host, p.auth));
        let _ = catalogues.save();
        self.private.retain(|x| x.key() != key);
        self.states.clear();
        self.history.clear();
        self.enter(Page::Home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, RawInput};

    pub(super) fn screen_text(picker: &mut Picker, cfg: &Config) -> Vec<String> {
        let ctx = egui::Context::default();
        let draw = |p: &mut Picker| {
            ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(866., 400.))),
                    ..Default::default()
                },
                |ui| {
                    p.show(ui.ctx(), cfg);
                },
            )
        };
        draw(picker).textures_delta.clear();
        let mut frame = draw(picker);
        frame.textures_delta.clear();
        frame
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn unsupported_login_method_never_offers_play_or_starts_an_update() -> anyhow::Result<()> {
        let mut cfg: Config =
            serde_json::from_str(r#"{"server_login_adapters":{"play.horizonxi.com":"future-provider"}}"#)?;
        let dir = std::env::temp_dir().join(format!("vana-adapter-test-{}", std::process::id()));
        let game = dir.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(f), b"game")?;
        }
        cfg.installed = true;
        cfg.select_profile(&horizon_profile(), dir.clone());
        let mut picker = Picker::dashboard(&cfg);
        let home = screen_text(&mut picker, &cfg);
        let action = picker.primary(&cfg);
        picker.chosen = horizon_profile();
        picker.enter(Page::Details);
        let labels = screen_text(&mut picker, &cfg);
        std::fs::remove_dir_all(dir)?;
        assert!(!home.iter().any(|t| t == "Play now"), "{home:?}");
        assert!(matches!(action, Action::Stay));
        assert!(picker.worker.is_none());
        assert!(labels.iter().any(|t| t.contains("Unsupported login method")), "{labels:?}");
        assert!(!labels.iter().any(|t| t == "Use this server"), "{labels:?}");
        assert!(labels.iter().any(|t| t == "Manage game files"), "{labels:?}");
        Ok(())
    }

    #[test]
    fn retired_preset_does_not_reappear_in_connections_after_an_upgrade() {
        let old = preset("Eden", "play.edenxi.com");
        let custom = preset("My server", "lan.example");
        let mut cfg = Config::default();
        for upgraded in [false, true] {
            if upgraded {
                cfg.select_profile(&custom, "custom-files".into());
                cfg.select_profile(&old, "previous-files".into());
            }
            let mut picker = Picker::dashboard(&cfg);
            picker.enter(Page::Home);
            let labels = screen_text(&mut picker, &cfg);
            assert!(!labels.iter().any(|s| s == "Eden" || s.contains(&old.host)), "{labels:?}");
            assert_eq!(labels.contains(&custom.name), upgraded);
            assert!(guide(&old.host).is_none());
            if upgraded {
                assert_eq!(cfg.server_game_dirs[&old.key()], PathBuf::from("previous-files"));
                assert!(cfg.login_adapter().is_err());
                picker.enter(Page::Library);
                let labels = screen_text(&mut picker, &cfg);
                assert!(labels.contains(&"Retired installation".to_string()), "{labels:?}");
            }
        }
    }

    #[test]
    fn custom_folder_keeps_command_warnings_and_returns_to_folders() {
        let cfg = Config::default();
        let mut picker = Picker::new(&cfg);
        picker.chosen = preset("Custom", "custom.example");
        picker.go(Page::Folders);
        picker.inspection = Some(Inspection {
            dir: PathBuf::from("custom-files"),
            mapped: 1,
            total: 1,
            present: 1,
            emotes: true,
            commands: Err("Missing or incompatible commands: /wave.".into()),
        });
        picker.go(Page::Inspect);
        let labels = screen_text(&mut picker, &cfg);
        assert!(labels.iter().any(|l| l.contains("/wave")), "{labels:?}");
        assert!(labels.iter().any(|l| l == "Use anyway"), "{labels:?}");
        assert!(matches!(picker.back(), Action::Stay));
        assert_eq!(picker.page, Page::Folders);
        picker.enter(Page::Custom);
        picker.form.host = "custom.example".into();
        let labels = screen_text(&mut picker, &cfg);
        assert!(labels.iter().any(|l| l == "Try this server"), "{labels:?}");
    }

    #[test]
    fn custom_server_can_use_a_clean_base_and_play_after_profile_reload() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-custom-profile-{}", std::process::id()));
        let game = dir.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(name), b"base")?;
        }
        let mut cfg = Config { game_dir: dir.clone(), installed: true, ..Default::default() };
        let mut picker = Picker::new(&cfg);
        picker.form.host = "custom.example".into();
        picker.enter(Page::Custom);
        let details = screen_text(&mut picker, &cfg);
        assert!(details.iter().any(|t| t == "Try this server"), "{details:?}");
        picker.chosen = picker.form.profile().unwrap();
        let folder = picker.try_folder(&cfg).expect("use an existing clean base");
        let Action::Use(profile, path, None) = picker.select(&folder) else { panic!("expected a usable profile") };
        assert_eq!(profile.host, "custom.example");
        cfg.select_profile(&profile, path);
        let saved: Config = serde_json::from_slice(&serde_json::to_vec(&cfg)?)?;
        let mut launcher = Picker::dashboard(&saved);
        assert_eq!(saved.ffxi_dir(), game);
        assert!(matches!(launcher.primary(&saved), Action::Play));
        assert!(launcher.worker.is_none());
        launcher.chosen = profile;
        launcher.enter(Page::Details);
        let ready = screen_text(&mut launcher, &saved);
        std::fs::remove_dir_all(dir)?;
        assert!(ready.iter().any(|t| t == "Use this server"), "{ready:?}");
        assert!(ready.iter().any(|t| t == "Edit connection"), "{ready:?}");
        Ok(())
    }

    #[test]
    fn era_servers_offer_their_own_dat_install_and_setup_guide() {
        let cfg = Config::default();
        for (name, host) in [("Phoenix", "play.phoenix-xi.com"), ("Supernova", "login.supernovaffxi.com")] {
            let mut picker = Picker::new(&cfg);
            let p = picker.private.iter().find(|p| p.name == name).expect("Missing private server").clone();
            assert_eq!(p.key(), host);
            assert!(cfg.login_adapter_for(&p).is_ok());
            assert!(guide(host).unwrap().1.starts_with("https://"));
            picker.chosen = p;
            for page in [Page::Details, Page::Files] {
                picker.enter(page);
                let labels = screen_text(&mut picker, &cfg);
                assert!(labels.contains(&format!("Install {name}")), "{labels:?}");
                assert!(labels.iter().any(|s| s.contains("DAT")), "{labels:?}");
            }
            picker.enter(Page::Install);
            let labels = screen_text(&mut picker, &cfg);
            assert!(labels.iter().any(|s| s.contains(name)), "{labels:?}");
            assert!(!labels.iter().any(|s| s.contains("CatsEye")), "{labels:?}");
        }
    }

    #[test]
    fn vanadreams_offers_setup_from_its_own_downloads() {
        let cfg = Config::default();
        let mut picker = Picker::new(&cfg);
        let server = picker.private.iter().find(|p| p.name == "VanaDreams").expect("VanaDreams preset");
        assert_eq!(server.host, "vanadreams.online");
        assert_eq!(guide(&server.host).unwrap().1, "https://vanadreams.org/download");
        picker.chosen = server.clone();
        picker.enter(Page::Details);
        let labels = screen_text(&mut picker, &cfg);
        assert!(labels.iter().any(|s| s.contains("password") && s.contains("Create account")), "{labels:?}");
        picker.enter(Page::Files);
        let labels = screen_text(&mut picker, &cfg);
        assert!(labels.iter().any(|s| s == "Install VanaDreams"), "{labels:?}");
        assert!(labels.iter().any(|s| s == "Install via torrent"));
        assert!(labels.iter().any(|s| s == "Install from server URL"));
        assert!(labels.iter().any(|s| s == "Choose existing folder"));
    }

    #[test]
    fn catseye_preset_matches_official_ashita_boot_host() {
        let picker = Picker::new(&Config::default());
        let cat = picker.private.iter().find(|p| p.name == "CatsEyeXI").unwrap();
        assert_eq!(cat.host, "server.catseyexi.com");
    }

    #[test]
    fn resuming_catseye_requires_a_deliberate_file_check() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-resume-check-{}", std::process::id()));
        let dir = root.join("SquareEnix");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            root.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","source":"catseye:main","build":1,"pending":1}"#,
        )?;
        let mut cfg = Config::default();
        let mut picker = Picker::dashboard(&cfg);
        picker.chosen = preset("CatsEyeXI", distribution::CAT);
        cfg.server_game_dirs.insert(picker.chosen.key(), dir.clone());
        picker.go(Page::Files);
        picker.start_download(&cfg, Provider::CatsEye, Some(root.clone()), Request::Review);
        let labels = screen_text(&mut picker, &cfg);
        assert!(picker.worker.is_none());
        assert!(labels.iter().any(|s| s == "Verify and resume"), "{labels:?}");
        assert!(!labels.iter().any(|s| s == "Play installed version"));
        picker.back();
        assert_eq!(picker.page, Page::Files);
        assert!(horizon::pending(&dir));
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn catseye_updates_follow_the_selected_managed_installation() -> anyhow::Result<()> {
        let temp = std::env::temp_dir().join(format!("vana-previous-{}", std::process::id()));
        let profile = temp.join("Library/profiles/connect.catseyexi.com");
        let dir = profile.join("SquareEnix");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            profile.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","server":"connect.catseyexi.com","source":"catseye:main","build":1}"#,
        )?;
        let mut cfg = Config::default();
        let mut picker = Picker::new(&cfg);
        picker.chosen = preset("CatsEyeXI", distribution::CAT);
        let standard = picker.catseye_update_root(&cfg);
        cfg.server_game_dirs.insert(picker.chosen.key(), dir);
        let selected = picker.catseye_update_root(&cfg);
        picker.enter(Page::Install);
        let labels = screen_text(&mut picker, &cfg);
        std::fs::remove_dir_all(&temp)?;
        assert_eq!(selected, profile);
        assert!(labels.iter().any(|s| s == "Check for updates"), "{labels:?}");
        assert!(!labels.iter().any(|s| s.contains("separate game folder")));
        assert_eq!(picker.catseye_update_root(&cfg), standard);
        Ok(())
    }

    #[test]
    fn catseye_reuses_the_original_managed_folder_only_for_the_right_server() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-cats-login-{}", std::process::id()));
        let profile = dir.join("Library/profiles/connect.catseyexi.com");
        let root = profile.join("SquareEnix");
        let game = root.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for file in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(file), b"fixture")?;
        }
        std::fs::write(profile.join(".vana-rom-v1.json"), b"{}")?;
        std::fs::write(
            profile.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","server":"connect.catseyexi.com","source":"catseye:main","build":1}"#,
        )?;
        let cat = preset("CatsEyeXI", distribution::CAT);
        assert_eq!(checked_folder(&root, &cat), Ok(root.clone()));
        assert!(checked_folder(&root, &preset("Other", "other.example")).is_err());
        assert!(checked_folder(&root, &preset("Retail", RETAIL)).is_err());
        let mut cfg = Config::default();
        cfg.select_profile(&cat, root);
        let mut p = Picker::new(&cfg);
        p.enter(Page::Details);
        assert!(screen_text(&mut p, &cfg).iter().any(|t| t == "Edit connection"));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn launcher_shows_custom_host_hint_until_valid_and_offers_a_direct_try() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-custom-try-{}", std::process::id()));
        let game = dir.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(name), b"base")?;
        }
        let cfg = Config { game_dir: dir.clone(), ..Default::default() };
        let mut p = Picker::new(&cfg);
        p.enter(Page::Custom);
        let blank = screen_text(&mut p, &cfg);
        p.form.host = "192.168.1.20".into();
        let valid = screen_text(&mut p, &cfg);
        p.chosen = p.form.profile().unwrap();
        let folder = p.try_folder(&cfg).expect("use the existing clean base");
        assert!(
            matches!(p.select(&folder), Action::Use(profile, path, None) if profile.host == "192.168.1.20" && path == dir)
        );
        std::fs::remove_dir_all(dir)?;
        assert!(blank.iter().any(|t| t.contains("Enter a host")), "{blank:?}");
        assert_eq!(p.form.profile().unwrap().name, "192.168.1.20");
        assert!(valid.iter().any(|t| t == "Try this server"), "{valid:?}");
        Ok(())
    }

    #[test]
    fn local_inventory_includes_other_completed_bases_but_skips_pending_and_target() -> anyhow::Result<()> {
        let storage = std::env::temp_dir().join(format!("vana-inventory-{}", std::process::id()));
        let other = storage.join("Game/Vana/Bases/other.example");
        let pending = storage.join("Game/Vana/Servers/pending.example/SquareEnix");
        let target = storage.join("Game/Vana/Servers/selected.example/SquareEnix");
        for dir in [&other, &pending, &target] {
            let game = dir.join("FINAL FANTASY XI");
            std::fs::create_dir_all(&game)?;
            for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
                std::fs::write(game.join(f), b"game")?;
            }
        }
        std::fs::write(pending.parent().unwrap().join(".vana-install.json"), br#"{"build":1,"pending":2}"#)?;
        let mut cfg = Config::default();
        cfg.game_dir = target.clone();
        cfg.server_game_dirs.insert("pending.example".into(), pending);
        let candidates =
            Picker::reuse_sources(&cfg, &target.join("FINAL FANTASY XI"), &storage.join("empty"), &storage);
        std::fs::remove_dir_all(&storage)?;
        assert_eq!(candidates, vec![other.join("FINAL FANTASY XI")]);
        Ok(())
    }

    #[test]
    fn manual_updates_persist_and_play_does_not_start_a_download() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-manual-{}", std::process::id()));
        let dir = root.join("SquareEnix");
        let game = dir.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for file in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(file), b"game")?;
        }
        std::fs::write(root.join(".horizon-vana.json"), br#"{"format":"horizon-vana-1","build":21,"source":""}"#)?;
        let mut cfg: Config = serde_json::from_str("{}")?;
        assert!(cfg.automatic_updates);
        cfg.installed = true;
        cfg.game_dir = dir.clone();
        cfg.select_profile(&horizon_profile(), dir.clone());
        cfg.automatic_updates = false;
        let cfg: Config = serde_json::from_slice(&serde_json::to_vec(&cfg)?)?;
        let mut picker = Picker::dashboard(&cfg);
        assert!(!cfg.automatic_updates);
        assert!(matches!(picker.primary(&cfg), Action::Play));
        assert!(picker.worker.is_none());
        assert!(matches!(Provider::registered(&horizon_profile(),&dir),Some(Provider::Archive(s)) if s.is_empty()));
        assert!(Provider::registered(&preset("CatsEyeXI", distribution::CAT), &dir).is_none());
        picker.inspection = Some(Inspection { dir, mapped: 3, total: 3, present: 2, commands: Ok(()), emotes: true });
        picker.enter(Page::Inspect);
        let labels = screen_text(&mut picker, &cfg);
        std::fs::remove_dir_all(root)?;
        assert!(labels.iter().any(|s| s == "Repair game files"), "{labels:?}");
        Ok(())
    }

    #[test]
    fn automatic_setup_puts_the_download_action_on_the_server_page() {
        let cfg = Config::default();
        for (server, label) in [
            (horizon_profile(), "Install HorizonXI"),
            (preset("CatsEyeXI", distribution::CAT), "Install CatsEyeXI"),
            (preset("VanaDreams", horizon::DREAMS), "Install VanaDreams"),
        ] {
            let mut picker = Picker::dashboard(&cfg);
            picker.chosen = server;
            picker.enter(Page::Details);
            let labels = screen_text(&mut picker, &cfg);
            assert!(labels.iter().any(|s| s == label), "{labels:?}");
            if picker.chosen.host == HORIZON {
                assert!(labels.iter().any(|s| s.contains("BitTorrent")));
            }
            assert!(picker.worker.is_none());
        }
    }

    #[test]
    fn sharing_is_automatic_for_existing_horizon_and_downloads_are_configurable() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-legacy-ui-{}", std::process::id()));
        let dir = root.join("SquareEnix");
        let game = dir.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for name in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(name), b"test")?;
        }
        std::fs::write(root.join(".horizon-vana.json"), br#"{"format":"horizon-vana-1","build":21,"source":""}"#)?;
        let mut cfg = Config::default();
        cfg.server_game_dirs.insert(HORIZON.into(), dir);
        let mut picker = Picker::dashboard(&cfg);
        picker.chosen = horizon_profile();
        picker.enter(Page::Files);
        let files = screen_text(&mut picker, &cfg);
        picker.enter(Page::Preferences);
        let settings = screen_text(&mut picker, &cfg);
        std::fs::remove_dir_all(root)?;
        assert!(files.iter().any(|s| s == "Check for updates"));
        assert!(!files.iter().any(|s| s.contains("Share DAT") || s.contains("Copy and switch")), "{files:?}");
        assert!(settings.iter().any(|s| s == "Automatic updates"), "{settings:?}");
        Ok(())
    }

    #[test]
    fn horizon_files_resume_an_interrupted_archive_alongside_catseye() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-horizon-resume-{}", std::process::id()));
        std::fs::create_dir_all(&root)?;
        let mut cfg = Config { server: distribution::CAT.into(), ..Default::default() };
        let mut picker = Picker::new(&cfg);
        picker.chosen = horizon_profile();
        cfg.server_game_dirs.insert(picker.chosen.key(), root.join("SquareEnix"));
        let marker = root.join(".horizon-vana.json");
        std::fs::write(&marker, br#"{"format":"horizon-vana-1","build":0,"pending":21,"source":""}"#)?;
        picker.enter(Page::Files);
        let partial = screen_text(&mut picker, &cfg);
        std::fs::write(marker, br#"{"format":"horizon-vana-1","build":21,"source":""}"#)?;
        let finished = screen_text(&mut picker, &cfg);
        std::fs::remove_dir_all(root)?;
        assert!(partial.iter().any(|t| t == "Resume installation"), "{partial:?}");
        assert!(!partial.iter().any(|t| t == "Check for updates"));
        assert!(finished.iter().any(|t| t == "Check for updates"), "{finished:?}");
        assert_eq!(cfg.server, distribution::CAT);
        Ok(())
    }

    #[test]
    fn checking_installed_catseye_shows_no_installer_until_changes_are_needed() {
        let cfg = Config::default();
        let mut p = Picker::dashboard(&cfg);
        p.chosen = preset("CatsEyeXI", distribution::CAT);
        p.begin_catseye(true);
        p.base = Some(Default::default());
        p.progress.deferred_base.store(true, std::sync::atomic::Ordering::Relaxed);
        p.enter(Page::Busy);
        let labels = screen_text(&mut p, &cfg);
        assert!(labels.iter().any(|t| t == "Checking for updates…"), "{labels:?}");
        assert!(!labels.iter().any(|t| t.starts_with("Step ") || t == "Verify installation"));
        assert!(labels.iter().any(|t| t == "Stop"));
        p.progress.report(horizon::Step::Changes, 1, 3, "Downloading changes".into());
        let labels = screen_text(&mut p, &cfg);
        assert!(labels.iter().any(|t| t == "Download server changes"));
    }

    #[test]
    fn launcher_shows_install_state_and_remaining_steps() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("vana-launch-status-{}", std::process::id()));
        let game = dir.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for file in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(file), b"fixture")?;
        }
        let cfg = Config { game_dir: dir.clone(), ..Default::default() };
        let mut p = Picker::new(&cfg);
        let ready = screen_text(&mut p, &cfg);
        std::fs::write(dir.join(".vana-installing"), b"")?;
        p.enter(Page::Home);
        let partial = screen_text(&mut p, &cfg);
        std::fs::remove_dir_all(dir)?;
        assert!(ready.iter().any(|t| t == "Ready"), "{ready:?}");
        assert!(partial.iter().any(|t| t == "Resume"), "{partial:?}");
        assert!(!partial.iter().any(|t| t == "Ready"));
        p.chosen = preset("CatsEyeXI", distribution::CAT);
        p.base = Some(Default::default());
        p.enter(Page::Busy);
        p.progress.deferred_base.store(true, std::sync::atomic::Ordering::Relaxed);
        p.progress.report(horizon::Step::Manifest, 0, 0, "Reading CatsEyeXI file lists".into());
        assert!(screen_text(&mut p, &cfg).iter().any(|t| t == "Step 1 of 4"));
        p.progress.deferred_base.store(false, std::sync::atomic::Ordering::Relaxed);
        let steps = screen_text(&mut p, &cfg);
        assert!(steps.iter().any(|t| t.starts_with("Step 1 of ")), "{steps:?}");
        assert!(steps.iter().any(|t| t == "Verify installation"));
        p.progress.report(horizon::Step::Idle, 0, 0, String::new());
        let base = screen_text(&mut p, &cfg);
        assert!(base.iter().any(|t| t == "Step 2 of 8"), "{base:?}");
        assert_eq!(p.install_status().unwrap().label(), "Download the FFXI installer");
        p.progress.report(horizon::Step::Compare, 500, 66109, "Checking local files".into());
        let compare = screen_text(&mut p, &cfg);
        assert!(compare.iter().any(|t| t == "Step 6 of 8"), "{compare:?}");
        assert!(compare.iter().any(|t| t.contains("files/s")));
        Ok(())
    }

    fn launcher_key(picker: &mut Picker, cfg: &Config, ctx: &egui::Context, key: Option<Key>) {
        let events = key
            .into_iter()
            .flat_map(|key| {
                [true, false].map(|pressed| Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    physical_key: None,
                    modifiers: Default::default(),
                })
            })
            .collect();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            assert!(matches!(picker.show(ui.ctx(), cfg), Action::Stay));
        });
        output.textures_delta.clear();
    }

    // Closing the picker on Play or Use draws its artwork and releases the last handle in one pass.
    fn submit_closing_frame(page: Page) -> anyhow::Result<()> {
        let gpu = crate::render::Gpu::headless()?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("launcher transition"),
            size: wgpu::Extent3d { width: 800, height: 400, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let cfg = Config::default();
        let ctx = egui::Context::default();
        let raw = || RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
            max_texture_side: Some(gpu.max_texture_2d as usize),
            ..Default::default()
        };
        let mut p = Picker::dashboard(&cfg);
        p.enter(page);
        let mut renderer = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        // Submit the upload separately, just as the dashboard is already visible before the tap.
        for _ in 0..3 {
            let mut frame = ctx.run_ui(raw(), |ui| {
                p.show(ui.ctx(), &cfg);
            });
            for (id, deltas) in &frame.textures_delta.set {
                for delta in deltas {
                    renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
                }
            }
            frame.textures_delta.clear();
        }
        gpu.queue.submit([]);
        let id = p.art.as_ref().unwrap().id();
        let mut picker = Some(p);
        let output = ctx.run_ui(raw(), |ui| {
            if let Some(mut p) = picker.take() {
                p.show(ui.ctx(), &cfg);
            }
        });
        let mut textures = output.textures_delta;
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        assert!(textures.free.contains(&id));
        assert!(jobs.iter().any(|j| matches!(&j.primitive, egui::epaint::Primitive::Mesh(m) if m.texture_id == id)));
        assert!(renderer.texture(&id).is_some());
        let screen =
            egui_wgpu::ScreenDescriptor { size_in_pixels: [800, 400], pixels_per_point: output.pixels_per_point };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let extra = renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &jobs, &screen);
        {
            let view = target.create_view(&Default::default());
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Default::default(),
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        super::super::submit_ui_frame(
            &gpu.queue,
            extra.into_iter().chain([encoder.finish()]),
            &mut renderer,
            &mut textures,
        );
        assert!(renderer.texture(&id).is_none());
        Ok(())
    }

    #[test]
    #[ignore = "requires a GPU adapter"]
    fn submit_last_dashboard_frame() -> anyhow::Result<()> {
        submit_closing_frame(Page::Dashboard)
    }

    #[test]
    #[ignore = "requires a GPU adapter"]
    fn submit_last_server_frame() -> anyhow::Result<()> {
        submit_closing_frame(Page::Details)
    }

    #[test]
    fn library_profiles_keep_ports_distinct() {
        let first = preset("One", "one.example");
        let mut alt = first.clone();
        alt.view += 1;
        assert_ne!(profile_root(&first), profile_root(&alt));
        assert!(library::is_profile(&profile_root(&alt)));
    }

    #[test]
    fn game_files_has_its_own_destination_before_install() {
        let cfg = Config { installed: false, game_dir: PathBuf::new(), ..Default::default() };
        let mut p = Picker::dashboard(&cfg);
        let ctx = egui::Context::default();
        for k in [Key::ArrowRight, Key::ArrowRight, Key::Enter] {
            launcher_key(&mut p, &cfg, &ctx, Some(k));
        }
        p.storage_access(true);
        assert_eq!(p.title(), "Game files");
        launcher_key(&mut p, &cfg, &ctx, Some(Key::Escape));
        assert_eq!(p.title(), "Vana Client");
        assert!(cfg.server_game_dirs.is_empty());
    }

    #[test]
    fn dashboard_keeps_play_separate_from_setup() {
        let cfg = Config { game_dir: PathBuf::new(), ..Default::default() };
        let mut p = Picker::dashboard(&cfg);
        assert_eq!(p.page, Page::Dashboard);
        assert!(matches!(p.primary(&cfg), Action::Stay));
        assert_eq!(p.page, Page::Storage);
        p.storage_access(true);
        assert_eq!(p.page, Page::Home);
        assert!(matches!(p.back(), Action::Stay));
        assert_eq!(p.page, Page::Dashboard);
        assert_eq!(dashboard::step(0, Key::ArrowRight), 1);
        assert_eq!(dashboard::step(1, Key::ArrowDown), 3);
    }

    #[test]
    fn launcher_pages_have_no_controller_prompt() {
        let ctx = egui::Context::default();
        for _ in [true, false] {
            let cfg = Config::default();
            let mut picker = Picker::dashboard(&cfg);
            for page in [Page::Dashboard, Page::Home, Page::Library, Page::Verify, Page::Preferences, Page::Custom] {
                picker.enter(page);
                launcher_key(&mut picker, &cfg, &ctx, None);
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
                });
                out.textures_delta.clear();
                let labels: Vec<_> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t.galley.text()),
                        _ => None,
                    })
                    .collect();
                assert!(labels.contains(&picker.title()), "Missing title for {page:?}");
                if page == Page::Home {
                    let choices = [
                        "Retail",
                        "Custom server",
                        "Private servers",
                        "HorizonXI",
                        "CatsEyeXI",
                        "VanaDreams",
                        "Phoenix",
                        "Supernova",
                    ];
                    let rows: Vec<_> = labels.iter().copied().filter(|s| choices.contains(s)).collect();
                    assert_eq!(rows, choices, "{labels:?}");
                    assert!(!labels.contains(&"Eden"));
                    assert_eq!(labels.iter().filter(|&&s| s == "Set up").count(), 6);
                    assert!(!labels.contains(&"Offline"), "{labels:?}");
                }
                assert!(
                    !labels.iter().any(|s| s.contains("controller") || s.contains("D-pad")),
                    "{page:?}: {labels:?}"
                );
            }
        }
    }

    #[test]
    fn installation_sizes_survive_reopening_on_another_server() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-reopen-{}", std::process::id()));
        let game = root.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(f), vec![1; 1024 * 1024])?;
        }
        let mut cfg = Config { game_dir: root.clone(), ..Default::default() };
        let profile = horizon_profile();
        cfg.server_game_dirs.insert(profile.key(), root.clone());
        let open = |cfg: &Config| {
            let mut picker = Picker::dashboard(cfg);
            picker.storage.cache = Arc::new(storage::Cache::new(root.join("sizes.json")));
            picker.enter(Page::Library);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                let labels = screen_text(&mut picker, cfg);
                if labels.iter().any(|t| t == "Refresh sizes") || std::time::Instant::now() >= until {
                    break labels;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        assert!(open(&cfg).iter().any(|t| t == "3.0 MiB on disk"));
        // An external change must wait for Refresh sizes, even across a server switch.
        std::fs::write(game.join("extra.dat"), vec![0; 1024 * 1024])?;
        cfg.select_connection(&profile, root.clone(), None);
        let labels = open(&cfg);
        std::fs::remove_dir_all(root)?;
        assert!(labels.iter().any(|t| t == "3.0 MiB on disk"), "{labels:?}");
        Ok(())
    }

    #[test]
    fn installations_show_disk_usage_and_count_a_linked_game_once() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(format!("vana-storage-ui-{}", std::process::id()));
        let game = root.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game)?;
        for f in ["VTABLE.DAT", "FTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(f), vec![1; 1024 * 1024])?;
        }
        let mut cfg = Config { game_dir: root.clone(), ..Default::default() };
        cfg.server_game_dirs.insert(horizon_profile().key(), root.clone());
        let mut picker = Picker::dashboard(&cfg);
        picker.enter(Page::Library);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let labels = loop {
            let labels = screen_text(&mut picker, &cfg);
            if labels.iter().any(|t| t.contains("shared")) || std::time::Instant::now() >= until {
                break labels;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        };
        std::fs::remove_dir_all(root)?;
        assert!(labels.iter().any(|t| t == "3.0 MiB on disk"), "{labels:?}");
        assert_eq!(labels.iter().filter(|t| t.contains("3.0 MiB shared")).count(), 2, "{labels:?}");
        assert!(labels.iter().any(|t| t == "Refresh sizes"));
        picker.enter(Page::Verify);
        assert!(!screen_text(&mut picker, &cfg).iter().any(|t| t.contains("on disk")));
        Ok(())
    }

    #[test]
    fn checking_an_installation_returns_to_its_page_and_keeps_the_active_profile() {
        let scratch = std::env::temp_dir().join(format!("vana-library-{}", std::process::id()));
        std::fs::create_dir(&scratch).unwrap();
        let root = scratch.join("SquareEnix");
        let game = root.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("VTABLE.DAT"), [1; 4]).unwrap();
        std::fs::write(game.join("FTABLE.DAT"), [0; 8]).unwrap();
        std::fs::write(game.join("FFXiMain.dll"), [0; 4]).unwrap();
        let mut cfg = Config { installed: false, game_dir: PathBuf::new(), ..Default::default() };
        cfg.server_game_dirs.insert(horizon_profile().key(), root.clone());
        let active = cfg.server.clone();
        let ctx = egui::Context::default();
        for page in [Page::Library, Page::Verify] {
            let mut picker = Picker::dashboard(&cfg);
            picker.open_storage(page);
            picker.storage_access(true);
            launcher_key(&mut picker, &cfg, &ctx, None);
            launcher_key(&mut picker, &cfg, &ctx, Some(Key::Enter));
            if page == Page::Library {
                assert_eq!(picker.page, Page::Files);
                launcher_key(&mut picker, &cfg, &ctx, Some(Key::Enter));
            }
            assert_eq!(picker.page, Page::Busy);
            let start = std::time::Instant::now();
            while picker.page == Page::Busy && start.elapsed().as_secs() < 5 {
                launcher_key(&mut picker, &cfg, &ctx, None);
                std::thread::yield_now();
            }
            assert_eq!(picker.page, Page::Inspect, "{}", picker.note);
            launcher_key(&mut picker, &cfg, &ctx, Some(Key::Enter));
            if page == Page::Library {
                assert_eq!(picker.page, Page::Files);
                launcher_key(&mut picker, &cfg, &ctx, Some(Key::Escape));
            }
            assert_eq!(picker.page, page);
            launcher_key(&mut picker, &cfg, &ctx, Some(Key::Escape));
            assert_eq!(picker.page, Page::Dashboard);
            assert_eq!(cfg.server, active);
        }
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn server_profiles_check_real_folder_and_reject_cross_server_import() {
        let scratch = std::env::temp_dir().join(format!("vana-profile-{}", std::process::id()));
        let root = scratch.join("SquareEnix");
        let game = root.join("FINAL FANTASY XI");
        std::fs::create_dir(&scratch).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        for f in ["FTABLE.DAT", "VTABLE.DAT", "FFXiMain.dll"] {
            std::fs::write(game.join(f), [0; 4]).unwrap();
        }
        let p = preset("Home", "home.example");
        assert_eq!(checked_folder(&game, &p), Ok(root.clone()));
        let mut cfg = Config { game_dir: root.clone(), installed: true, ..Default::default() };
        cfg.select_profile(&p, root.clone());
        let mut home = Picker::dashboard(&cfg);
        assert!(matches!(home.primary(&cfg), Action::Play));
        std::fs::write(scratch.join(".horizon-vana.json"), br#"{"format":"horizon-vana-1","build":27}"#).unwrap();
        assert!(checked_folder(&root, &p).is_err());
        assert!(matches!(home.primary(&cfg), Action::Stay));
        assert!(checked_folder(&root, &horizon_profile()).is_ok());
        std::fs::write(scratch.join(".horizon-vana.json"), br#"{"format":"horizon-vana-1","build":27,"pending":28}"#)
            .unwrap();
        assert!(checked_folder(&root, &horizon_profile()).is_err());
        std::fs::remove_file(scratch.join(".horizon-vana.json")).unwrap();
        std::fs::write(
            scratch.join(".vana-install.json"),
            br#"{"format":"vana-zip-1","build":2,"source":"https://a.example/v.json","server":"live.example"}"#,
        )
        .unwrap();
        assert!(checked_folder(&root, &p).is_err());
        assert!(checked_folder(&root, &preset("Live", "live.example")).is_ok());
        std::fs::remove_dir_all(scratch).unwrap();
    }
    #[test]
    fn server_profiles_inspect_without_loading_mods() {
        let scratch = std::env::temp_dir().join(format!("vana-table-{}", std::process::id()));
        let game = scratch.join("FINAL FANTASY XI");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("VTABLE.DAT"), [1; 4]).unwrap();
        std::fs::write(game.join("FTABLE.DAT"), [0; 2]).unwrap();
        std::fs::write(game.join("FFXiMain.dll"), [0; 4]).unwrap();
        let inspect = |p: &Path| super::inspect(p, &Default::default());
        assert!(inspect(&scratch).is_err());
        std::fs::write(game.join("FTABLE.DAT"), [0; 8]).unwrap();
        let report = inspect(&scratch).unwrap();
        assert_eq!(report.mapped, 4);
        assert_eq!((report.present, report.total), (0, 1));
        let rom = game.join("ROM/0");
        std::fs::create_dir_all(&rom).unwrap();
        std::fs::write(rom.join("0.DAT"), []).unwrap();
        assert_eq!(inspect(&scratch).unwrap().present, 0);
        std::fs::write(rom.join("0.DAT"), [1]).unwrap();
        let present = inspect(&scratch).unwrap();
        assert_eq!((present.present, present.total), (1, 1));
        assert!(report.commands.unwrap_err().contains("Cannot read") && !report.emotes);
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    #[ignore = "Set VANA_CHECK_FOLDER to a complete, locally installed game folder"]
    fn check_local_stock_files() {
        let dir = PathBuf::from(std::env::var_os("VANA_CHECK_FOLDER").expect("VANA_CHECK_FOLDER"));
        let root = firstrun::existing(&dir).unwrap();
        let result = inspect(&root, &Default::default()).unwrap();
        println!(
            "Mapped {} IDs, {} of {} files present. Basic commands {}. English emotes {}.",
            result.mapped,
            result.present,
            result.total,
            result.commands.is_ok(),
            result.emotes
        );
        assert_eq!(result.present, result.total);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn server_profiles_first_install_reaches_download_before_login() {
        let cfg = Config { game_dir: PathBuf::new(), first_start: true, ..Default::default() };
        let mut picker = Picker::setup(&cfg);
        let ctx = egui::Context::default();
        let mut frame = |access, key: Option<Key>| {
            let events = key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(|pressed| Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        physical_key: None,
                        modifiers: Default::default(),
                    })
                })
                .collect();
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    picker.storage_access(access);
                    assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
                },
            );
            out.textures_delta.clear();
            picker.title().to_string()
        };
        assert_eq!(frame(false, None), "Set up Vana");
        assert_eq!(frame(true, None), "Choose a server");
        assert_eq!(frame(true, Some(Key::Enter)), "Retail");
        assert_eq!(frame(true, Some(Key::Escape)), "Choose a server");
        frame(true, None);
        assert_eq!(frame(true, Some(Key::ArrowDown)), "Choose a server");
        assert_eq!(frame(true, Some(Key::Enter)), "Custom server");
        assert!(cfg.username.is_empty() && cfg.game_dir.as_os_str().is_empty());
    }

    #[cfg(target_os = "android")]
    #[test]
    fn separate_finger_taps_do_not_scroll_the_server_list() {
        let mut cfg = Config::default();
        for i in 1..=4 {
            let p = preset(&format!("Local {i}"), &format!("host{i}.example"));
            cfg.server_profiles.insert(p.key(), p);
        }
        let mut picker = Picker::new(&cfg);
        let ctx = egui::Context::default();
        let mut frame = |tap: Option<(f32, bool)>| {
            let mut events = Vec::new();
            if let Some((y, pressed)) = tap {
                let pos = egui::pos2(380., y);
                super::super::android_pointer_events(
                    &mut events,
                    pos,
                    Some((egui::PointerButton::Primary, pressed)),
                    true,
                );
            }
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    picker.show(ui.ctx(), &cfg);
                },
            );
            out.textures_delta.clear();
            out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Private servers" => Some(t.pos.y),
                _ => None,
            })
        };
        for _ in 0..4 {
            frame(None);
        }
        let heading = frame(None).unwrap();
        // Tap the divider, lift, then tap a different position without dragging.
        frame(Some((188., true)));
        frame(Some((188., false)));
        frame(None);
        assert_eq!(frame(Some((96., true))), Some(heading));
        assert_eq!(frame(None), Some(heading));
        frame(Some((96., false)));
        assert_eq!(picker.title(), "Retail");
    }

    #[cfg(target_os = "android")]
    #[test]
    fn server_profiles_swipe_to_a_saved_server_without_opening_a_row() {
        let mut cfg = Config::default();
        for i in 1..=3 {
            let p = preset(&format!("Local {i}"), &format!("host{i}.example"));
            cfg.server_profiles.insert(p.key(), p);
        }
        let mut picker = Picker::new(&cfg);
        let ctx = egui::Context::default();
        // Android supplies pointer movement and left-button events for a finger.
        let mut frame = |y, button: Option<bool>| {
            let pos = egui::pos2(370., y);
            let mut events = Vec::new();
            super::super::android_pointer_events(
                &mut events,
                pos,
                button.map(|p| (egui::PointerButton::Primary, p)),
                true,
            );
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
                },
            );
            out.textures_delta.clear();
            picker.title().to_string()
        };
        for _ in 0..4 {
            frame(325., None);
        }
        frame(325., Some(true));
        for y in (88..325).rev().step_by(9) {
            frame(y as f32, None);
        }
        assert_eq!(frame(88., Some(false)), "Servers");
        for _ in 0..90 {
            frame(320., None);
        }
        frame(360., Some(true));
        assert_eq!(frame(360., Some(false)), "Local 3");
    }

    #[test]
    fn server_profiles_touch_opens_a_preset_and_returns() {
        let cfg = Config::default();
        let mut picker = Picker::new(&cfg);
        let ctx = egui::Context::default();
        let mut tap = |x, y| {
            let pos = egui::pos2(x, y);
            for pressed in [None, None, None, Some(true), Some(false)] {
                let mut events = vec![Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: Default::default(),
                    });
                }
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 400.))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
                });
                out.textures_delta.clear();
            }
            picker.title().to_string()
        };
        assert_eq!(tap(370., 95.), "Retail");
        assert_eq!(tap(60., 32.), "Servers");
        assert_eq!(tap(370., 148.), "Custom server");
        // Neither action should start a lookup while the host is empty.
        assert_eq!(tap(370., 281.), "Custom server");
        assert_eq!(tap(370., 338.), "Custom server");
        assert_eq!(tap(60., 32.), "Servers");
        assert_eq!(tap(370., 230.), "HorizonXI");
        // Back stays at the upper left of the full page at every depth.
        assert_eq!(tap(60., 32.), "Servers");
    }

    #[test]
    fn profile_url_does_not_require_a_custom_host() {
        let cfg = Config::default();
        let mut picker = Picker::new(&cfg);
        picker.enter(Page::Custom);
        let ctx = egui::Context::default();
        launcher_key(&mut picker, &cfg, &ctx, None);
        launcher_key(&mut picker, &cfg, &ctx, Some(Key::ArrowUp));
        launcher_key(&mut picker, &cfg, &ctx, Some(Key::Enter));
        assert_eq!(picker.title(), "Server download");
        launcher_key(&mut picker, &cfg, &ctx, Some(Key::Escape));
        assert_eq!(picker.page, Page::Custom);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn typing_a_custom_host_keeps_keyboard_and_form_in_place() {
        let cfg = Config::default();
        let mut picker = Picker::new(&cfg);
        picker.enter(Page::Custom);
        let ctx = egui::Context::default();
        launcher_key(&mut picker, &cfg, &ctx, None);
        launcher_key(&mut picker, &cfg, &ctx, Some(Key::Enter));
        let mut action_y = None;
        for ch in "192.168.1.2".chars() {
            let mut frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(866., 400.))),
                    events: vec![Event::Text(ch.to_string())],
                    ..Default::default()
                },
                |ui| {
                    assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
                },
            );
            frame.textures_delta.clear();
            let mut ime = frame.platform_output.ime.expect("keyboard stays open");
            assert!(!super::super::android_keyboard_tap(&mut ime, None));
            assert!(!ime.should_interrupt_composition);
            let y = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "Try this server" => Some(t.pos.y),
                    _ => None,
                })
                .expect("action visible");
            assert_eq!(*action_y.get_or_insert(y), y);
        }
        assert_eq!(picker.form.host, "192.168.1.2");
    }

    #[cfg(target_os = "android")]
    #[test]
    fn android_field_taps_reopen_without_an_ime_hide_show_cycle() {
        let rect = Rect::from_min_size(egui::pos2(15., 40.), vec2(150., 32.));
        for pos in [None, Some(egui::Pos2::ZERO), Some(rect.center())] {
            let mut ime = egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect,
                cursor_rect: rect,
                should_interrupt_composition: true,
            };
            assert_eq!(super::super::android_keyboard_tap(&mut ime, pos), pos == Some(rect.center()));
            assert!(!ime.should_interrupt_composition);
        }
    }

    #[test]
    fn server_profiles_navigate_back_without_changing_login() {
        let cfg = Config { server: HORIZON.to_owned(), ..Config::default() };
        let mut picker = Picker::new(&cfg);
        let ctx = egui::Context::default();
        let mut frame = |key| {
            let raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 400.))),
                events: [true, false]
                    .map(|pressed| Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        physical_key: None,
                        modifiers: Default::default(),
                    })
                    .into(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                assert!(matches!(picker.show(ui.ctx(), &cfg), Action::Stay));
            });
            out.textures_delta.clear();
            picker.title().to_owned()
        };
        assert_eq!(frame(Key::ArrowDown), "Servers");
        assert_eq!(frame(Key::Enter), "CatsEyeXI");
        assert_eq!(frame(Key::Escape), "Servers");
        assert_eq!(frame(Key::Enter), "CatsEyeXI");
        assert_eq!(cfg.server, HORIZON);
    }
}
