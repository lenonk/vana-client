//! Route a user action to the installer that owns the selected profile.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Request {
    Install,
    Repair,
    Review,
    Play,
}

pub(super) enum Provider {
    CatsEye,
    Overlay(&'static overlay::Pack),
    Archive(String),
}

impl Provider {
    /// Only an existing managed install can update on Play. A custom port,
    /// snapshot or manually selected folder must never inherit a preset's feed.
    pub(super) fn registered(p: &ServerProfile, dir: &Path) -> Option<Self> {
        horizon::check_owner(dir, &p.host).ok()?;
        let source = horizon::installed_source(dir)?;
        let key = p.key();
        match (key.as_str(), source.as_str()) {
            (HORIZON, "") | (horizon::DREAMS, horizon::DREAMS_SOURCE) => Some(Self::Archive(source)),
            (distribution::CAT, "catseye:main") => Some(Self::CatsEye),
            _ if guide(&p.host).is_none() && p.host != RETAIL && source.starts_with("https://") => {
                Some(Self::Archive(source))
            }
            _ => None,
        }
    }

    fn preset(p: &ServerProfile) -> Option<Self> {
        match p.key().as_str() {
            HORIZON => Some(Self::Archive(String::new())),
            horizon::DREAMS => Some(Self::Archive(horizon::DREAMS_SOURCE.into())),
            distribution::CAT => Some(Self::CatsEye),
            key => overlay::preset(key).map(Self::Overlay),
        }
    }

    fn detail(&self) -> &str {
        match self {
            Self::CatsEye => "Download missing files  /  Up to 35 GB for setup",
            Self::Overlay(_) => "Square Enix base + server DATs  /  Up to 35 GB for setup",
            Self::Archive(s) if s.is_empty() => "BitTorrent  /  Peers can see your IP",
            Self::Archive(s) if s == horizon::DREAMS_SOURCE => "Download from vanadreams.org",
            Self::Archive(s) => s,
        }
    }
}

impl Picker {
    /// Show the primary action both on the server card and in Game files.
    pub(super) fn download_button(
        &mut self,
        ui: &mut Ui,
        u: f32,
        cfg: &Config,
        dir: Option<&Path>,
        repair: bool,
    ) -> bool {
        let saved = dir.and_then(|d| Provider::registered(&self.chosen, d));
        let registered = saved.is_some();
        let Some(provider) = saved.or_else(|| Provider::preset(&self.chosen)) else { return false };
        let fixed = match &provider {
            Provider::Overlay(pack) => Some(pack.source),
            _ => None,
        };
        // A fixed release is repaired explicitly. Play never initiates a reinstall.
        let managed = fixed.map(|_| profile_root(&self.chosen).join("SquareEnix"));
        let dir = managed.as_deref().or(dir);
        let linked = registered || fixed.is_some() && dir.and_then(horizon::installed_source).as_deref() == fixed;
        let resume = linked && dir.is_some_and(horizon::pending);
        let label = if resume {
            "Resume installation".into()
        } else if (repair || fixed.is_some()) && linked {
            "Repair game files".into()
        } else if linked {
            "Check for updates".into()
        } else {
            format!("Install {}", self.chosen.name)
        };
        if !self.nav.button(ui, u, &label, provider.detail()) {
            return false;
        }
        // Explicit checks stay reviewable. A direct install starts only when
        // the user taps Install or Resume, never while browsing the list.
        let request = if repair && linked && !resume {
            Request::Repair
        } else if cfg.automatic_updates && (!linked || resume) {
            Request::Install
        } else {
            Request::Review
        };
        let dest = if linked { dir.and_then(Path::parent).map(Path::to_owned) } else { None };
        self.start_download(cfg, provider, dest, request);
        true
    }

    pub(super) fn start_download(&mut self, cfg: &Config, provider: Provider, dest: Option<PathBuf>, request: Request) {
        match provider {
            Provider::Overlay(_) if request == Request::Review => self.go(Page::Install),
            Provider::Overlay(pack) => self.install_overlay(pack),
            Provider::CatsEye
                if request != Request::Repair
                    && dest.as_ref().is_some_and(|root| horizon::pending(&root.join("SquareEnix"))) =>
            {
                self.go(Page::ConfirmScan { play: false });
            }
            Provider::CatsEye if request == Request::Review => self.go(Page::Install),
            Provider::CatsEye => self.install_catseye(cfg, dest, request),
            Provider::Archive(source) => {
                let root = dest.unwrap_or_else(|| profile_root(&self.chosen));
                let sources = if request == Request::Repair && library::has_index(&root) {
                    Self::reuse_sources(
                        cfg,
                        &root.join("SquareEnix/FINAL FANTASY XI"),
                        &self.base_dir(),
                        &folder_pick::storage_root(),
                    )
                } else {
                    Vec::new()
                };
                self.check(root, source, request, sources);
            }
        }
    }

    pub(super) fn install_overlay(&mut self, pack: &'static overlay::Pack) {
        let root = profile_root(&self.chosen);
        let base = self.base_dir();
        // Only an updated, managed Square Enix tree can supply a stock DLL.
        // A server profile may have different tables even if most DATs match.
        let ready = base.parent().and_then(|dir| std::fs::read_dir(dir).ok()).and_then(|entries| {
            entries.flatten().map(|e| e.path()).find(|path| {
                !path.is_symlink()
                    && !library::needs_pooling(path)
                    && firstrun::install_complete(&library::game_path(path))
            })
        });
        self.progress = Default::default();
        let progress = self.progress.clone();
        self.base = ready.is_none().then(|| Arc::new(crate::install::Progress::default()));
        let base_progress = self.base.clone();
        self.go(Page::Busy);
        self.worker = Some(self.monitor().spawn(move || {
            if let Some(p) = base_progress {
                anyhow::ensure!(
                    !base.is_symlink()
                        && (!base.exists()
                            || firstrun::interrupted_install(&base)
                            || std::fs::read_dir(&base)?.next().is_none()),
                    "Base folder already contains other files."
                );
                firstrun::run(&base, &p)?;
            }
            let folder = pack.install(&root, &ready.unwrap_or(base), &progress)?;
            Ok(Finished::Ready(folder))
        }));
    }

    pub(super) fn check(&mut self, root: PathBuf, source: String, request: Request, sources: Vec<PathBuf>) {
        let host = self.chosen.host.clone();
        self.begin_update_check();
        let progress = self.progress.clone();
        self.go(Page::Busy);
        self.worker = Some(self.monitor().spawn(move || {
            let plan = horizon::plan_for(root, &source, request == Request::Repair, &sources, &progress)?;
            plan.check_host(&host)?;
            progress.check()?;
            Self::apply_plan(plan, request, &progress)
        }));
    }

    fn apply_plan(plan: horizon::Plan, request: Request, progress: &horizon::Progress) -> anyhow::Result<Finished> {
        let play = request == Request::Play;
        if play && plan.update().is_none() {
            return Ok(Finished::Play(false));
        }
        // Give a size warning before a full archive repair or a torrent that
        // was not explicitly selected on the server page.
        if matches!(request, Request::Review | Request::Repair) || plan.is_repair() || play && plan.is_torrent() {
            return Ok(Finished::Review(plan));
        }
        if plan.update().is_none() {
            return Ok(Finished::Ready(plan.folder()));
        }
        let result = horizon::install(plan, progress)?;
        if play { Ok(Finished::Play(true)) } else { Ok(Finished::Ready(result.folder())) }
    }
}
