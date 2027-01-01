//! Private server installations and saved accounts, selected together before sign-in.
use super::*;

pub(crate) const CATSEYE: &str = "server.catseyexi.com";
pub(crate) const OLD_CATSEYE: &str = "connect.catseyexi.com";
// Recognise earlier saved installations for storage and removal only.
pub(crate) const RETIRED_HOST: &str = "play.edenxi.com";

/// The two built-in sign-in methods have different credential types.
/// A profile can never redirect PlayOnline credentials to a private endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoginAdapter {
    Native,
    PlayOnline,
}

#[cfg(test)]
use std::path::Path;

/// Names are editable labels. A separate login or lobby endpoint is a separate identity.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerProfile {
    pub name: String,
    pub host: String,
    pub auth: u16,
    pub data: u16,
    pub view: u16,
}

impl ServerProfile {
    pub fn new(name: &str, host: &str, auth: u16, data: u16, view: u16) -> Result<Self, String> {
        let host = server_key(host);
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
            return Err("Enter a server name (1–32 characters).".into());
        }
        if host == "playonline"
            || host.len() > 253
            || host.split('.').any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err("Enter only a hostname or IPv4 address. Set ports in Advanced.".into());
        }
        if [auth, data, view].contains(&0) {
            return Err("Ports must be between 1 and 65535.".into());
        }
        Ok(Self { name: name.to_string(), host, auth, data, view })
    }

    pub fn key(&self) -> String {
        endpoint(&self.host, self.auth, self.data, self.view)
    }

    pub fn from_config(c: &Config) -> Self {
        let host = server_key(&c.server);
        let key = c.profile_key(&host);
        c.server_profiles.get(&key).cloned().unwrap_or_else(|| Self {
            name: host.clone(),
            host,
            auth: c.auth_port,
            data: c.data_port,
            view: c.view_port,
        })
    }
}

fn endpoint(host: &str, auth: u16, data: u16, view: u16) -> String {
    let host = server_key(host);
    if (auth, data, view) == (54231, 54230, 54001) || host == "playonline" {
        host
    } else {
        format!("{host}:{auth}-{data}-{view}")
    }
}

impl Config {
    pub(crate) fn resolve_login(&self, profile: &ServerProfile, host: &str) -> Result<LoginAdapter, &'static str> {
        if same_server(&profile.host, RETIRED_HOST) || same_server(host, RETIRED_HOST) {
            return Err("This server is no longer supported. Choose another server.");
        }
        let retail = |s: &str| same_server(s, "PlayOnline");
        let method = self.server_login_adapters.get(&profile.key()).map(String::as_str).unwrap_or("default");
        match (method, retail(&profile.host), retail(host)) {
            ("offline", _, _) => Err("Login is disabled for this server."),
            ("default" | "native", false, false) => Ok(LoginAdapter::Native),
            ("default" | "playonline", true, true) => Ok(LoginAdapter::PlayOnline),
            _ => Err("Unsupported login method for this server."),
        }
    }

    /// Launcher preview. Keep the selection with its profile when the login address is edited.
    pub(crate) fn login_adapter_for(&self, profile: &ServerProfile) -> Result<LoginAdapter, &'static str> {
        self.resolve_login(profile, &self.connection(profile).host)
    }

    /// Recheck the active endpoint at sign-in, including saved accounts and non-launcher requests.
    pub(crate) fn login_adapter(&self) -> Result<LoginAdapter, &'static str> {
        self.resolve_login(&ServerProfile::from_config(self), &self.server)
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn require_native_login(&self) -> Result<(), &'static str> {
        match self.login_adapter()? {
            LoginAdapter::Native => Ok(()),
            LoginAdapter::PlayOnline => Err("Use PlayOnline to manage a retail account."),
        }
    }

    /// Repair only the shipped preset. Never redirect a user's custom endpoint or its credentials.
    pub(super) fn repair_catseye_preset(&mut self) {
        if !self.server_profiles.get(OLD_CATSEYE).is_some_and(|p| p.name == "CatsEyeXI" && p.key() == OLD_CATSEYE)
            || self.server_profiles.contains_key(CATSEYE)
            || self.server_game_dirs.contains_key(CATSEYE)
        {
            return;
        }
        let mut p = self.server_profiles.remove(OLD_CATSEYE).unwrap();
        p.host = CATSEYE.into();
        self.server_profiles.insert(p.key(), p);
        if let Some(dir) = self.server_game_dirs.remove(OLD_CATSEYE) {
            self.server_game_dirs.insert(CATSEYE.into(), dir);
        }
        if let Some(dats) = self.profile_dats.remove(OLD_CATSEYE) {
            self.profile_dats.entry(CATSEYE.into()).or_insert(dats);
        }
        if let Some(adapter) = self.server_login_adapters.remove(OLD_CATSEYE) {
            self.server_login_adapters.entry(CATSEYE.into()).or_insert(adapter);
        }
        if endpoint(&self.server, self.auth_port, self.data_port, self.view_port) == OLD_CATSEYE {
            self.use_login(&SavedLogin { server: CATSEYE.into(), ..Default::default() });
        }
    }

    pub(crate) fn connection<'a>(&'a self, profile: &'a ServerProfile) -> &'a ServerProfile {
        self.server_connections.get(&profile.key()).unwrap_or(profile)
    }

    fn set_connection(&mut self, profile: &ServerProfile, address: ServerProfile) {
        let key = profile.key();
        if key == address.key() {
            self.server_connections.remove(&key);
        } else {
            self.server_connections.insert(key, address);
        }
    }

    pub(super) fn profile_key(&self, server: &str) -> String {
        if same_server(server, &self.server) {
            let key = endpoint(server, self.auth_port, self.data_port, self.view_port);
            if let Some((owner, _)) = self.server_connections.iter().find(|(_, p)| p.key() == key) {
                return owner.clone();
            }
            if self.server_profiles.contains_key(&key) {
                return key;
            }
        }
        server_key(server)
    }

    pub(super) fn account_scope(&self, server: &str) -> String {
        let k = self.profile_key(server);
        if let Some(address) = self.server_connections.get(&k)
            && same_server(server, &address.host)
        {
            return address.key();
        }
        if k == server_key(server) { String::new() } else { k }
    }

    #[cfg(any(target_os = "android", test))]
    pub fn select_profile(&mut self, p: &ServerProfile, dir: PathBuf) {
        self.select_connection(p, dir, None);
    }

    pub(crate) fn select_connection(&mut self, p: &ServerProfile, dir: PathBuf, address: Option<ServerProfile>) {
        let key = p.key();
        let old = self.profile_key(&self.server);
        if let Some(address) = address {
            self.set_connection(p, address);
        }
        self.server_profiles.insert(key.clone(), p.clone());
        let login = self.connection(p).clone();
        self.activate_endpoint(&old, &key, &login.host, login.auth, login.data, login.view);
        self.server_files_needed.remove(&key);
        self.server_game_dirs.insert(key, dir.clone());
        self.login_game_dir = Some(dir);
        self.refresh_lobby_version();
    }

    pub fn select_retail(&mut self) {
        self.server_files_needed.remove("playonline");
        self.activate_endpoint(&self.profile_key(&self.server), "playonline", "PlayOnline", 54231, 54230, 54001);
    }

    fn activate_endpoint(&mut self, old: &str, new: &str, server: &str, auth: u16, data: u16, view: u16) {
        if old != new && !self.mods.is_empty() {
            // Same distinction as the DAT and Lua pages in Settings.
            let lua = crate::modpack::lua_folders();
            let mut enabled = Vec::new();
            let selected = self.profile_dats.remove(new);
            for pack in self.mods.iter_mut().filter(|m| !lua.contains(&m.name)) {
                if pack.enabled {
                    enabled.push(pack.name.clone())
                }
                pack.enabled = selected.as_deref().is_some_and(|s| s.contains(&pack.name));
            }
            if let Some(sel) = &selected {
                for name in sel {
                    if !self.mods.iter().any(|m| &m.name == name) {
                        self.mods.push(super::ModRef::new(name, true));
                    }
                }
            }
            self.profile_dats.insert(old.to_owned(), enabled);
        }
        self.server = server.into();
        (self.auth_port, self.data_port, self.view_port) = (auth, data, view);
        self.login_game_dir = None;
        self.login_version = None;
        let login = self
            .saved_login(server, None)
            .cloned()
            .unwrap_or_else(|| SavedLogin { server: server.into(), ..Default::default() });
        self.use_login(&login);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_login_methods_are_local_and_scoped_to_the_profile() {
        let mut cfg: Config = serde_json::from_str("{}").unwrap();
        for host in [
            "play.horizonxi.com",
            CATSEYE,
            "play.phoenix-xi.com",
            "login.supernovaffxi.com",
            "vanadreams.online",
            "localhost",
        ] {
            let p = ServerProfile::new(host, host, 54231, 54230, 54001).unwrap();
            cfg.select_profile(&p, "game".into());
            assert_eq!(cfg.login_adapter(), Ok(LoginAdapter::Native));
            assert_eq!(cfg.login_adapter_for(&p), cfg.login_adapter());
        }
        let live = ServerProfile::new("Live", "game.example", 54231, 54230, 54001).unwrap();
        let test = ServerProfile::new("Test", "game.example", 55231, 55230, 55001).unwrap();
        let address = ServerProfile::new("Local", "localhost", 55231, 55230, 55001).unwrap();
        cfg.server_login_adapters.insert(test.key(), "offline".into());
        cfg.select_connection(&test, "test".into(), Some(address));
        let mut cfg: Config = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert!(cfg.login_adapter().is_err());
        assert_eq!(cfg.login_adapter_for(&test), cfg.login_adapter());
        cfg.select_profile(&live, "live".into());
        assert_eq!(cfg.login_adapter(), Ok(LoginAdapter::Native));
        cfg.server_login_adapters.insert(live.key(), "playonline".into());
        assert!(cfg.login_adapter().is_err());
        cfg.select_retail();
        assert_eq!(cfg.login_adapter(), Ok(LoginAdapter::PlayOnline));
        assert!(cfg.require_native_login().is_err());
        cfg.server_login_adapters.insert("playonline".into(), "native".into());
        assert!(cfg.login_adapter().is_err());
    }

    #[test]
    fn explicit_offline_profile_stays_offline_with_custom_ports_and_an_override() {
        let mut cfg = Config::default();
        let restricted = ServerProfile::new("Offline", "offline.example", 55231, 55230, 55001).unwrap();
        let local = ServerProfile::new("Local", "localhost", 54231, 54230, 54001).unwrap();
        cfg.server_login_adapters.insert(restricted.key(), "offline".into());
        cfg.select_profile(&restricted, "offline".into());
        assert!(cfg.require_native_login().is_err());
        cfg.select_connection(&restricted, "local".into(), Some(local));
        assert!(cfg.login_adapter_for(&restricted).is_err());
        assert!(cfg.require_native_login().is_err());
    }

    #[test]
    fn catseye_repair_keeps_install_and_separates_login_identities() {
        let mut c = Config::default();
        let old = ServerProfile::new("CatsEyeXI", "connect.catseyexi.com", 54231, 54230, 54001).unwrap();
        let dir = PathBuf::from("original-folder");
        c.select_profile(&old, dir.clone());
        c.server_login_adapters.insert(old.key(), "offline".into());
        c.trust_token = "old-only".into();
        c.saved_password = "old-only".into();
        c.repair_catseye_preset();
        assert_eq!(c.server, "server.catseyexi.com");
        assert!(!c.server_login_adapters.contains_key(OLD_CATSEYE));
        assert_eq!(c.login_adapter(), Err("Login is disabled for this server."));
        assert_eq!(c.server_game_dir(&c.server), Some(dir.as_path()));
        assert!(c.trust_token.is_empty() && c.saved_password.is_empty());
        let official = ServerProfile::from_config(&c);
        c.repair_catseye_preset();
        let alternate = ServerProfile::new("CatsEyeXI", "test.example", 54232, 54230, 54001).unwrap();
        c.username = "test".into();
        c.trust_token = "original-only".into();
        c.remember_login();
        c.mods.push(ModRef::new("fixture-overlay", true));
        c.select_connection(&official, dir.clone(), Some(alternate));
        assert!(c.mods[0].enabled);
        assert_eq!(c.server, "test.example");
        assert_eq!(c.auth_port, 54232);
        assert!(c.trust_token.is_empty() && c.saved_password.is_empty());
        let mut restored: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(ServerProfile::from_config(&restored), official);
        assert_eq!(restored.server_game_dir("test.example"), Some(dir.as_path()));
        restored.select_connection(&official, dir, Some(official.clone()));
        assert!(restored.mods[0].enabled);
        assert_eq!(restored.server, "server.catseyexi.com");
        assert_eq!(restored.trust_token, "original-only");
    }

    #[test]
    fn server_profiles_missing_binding_cannot_use_the_previous_game() {
        let mut c = Config::default();
        let p = ServerProfile::new("Home", "192.168.1.50", 54231, 54230, 54001).unwrap();
        c.select_profile(&p, "home".into());
        c.set_server_game_dir(&p.host, None);
        assert!(c.enter_server_game_dir().is_err());
        for host in ["PlayOnline", "https://ff.example", "../live", "host:123", "user@server"] {
            assert!(ServerProfile::new("Home", host, 54231, 54230, 54001).is_err());
        }
    }
    #[test]
    fn server_profiles_keep_dat_choices_local() {
        let mut c = Config { server: "live.example".into(), ..Default::default() };
        let live = ServerProfile::new("Live", "live.example", 54231, 54230, 54001).unwrap();
        let test = ServerProfile::new("Test", "test.example", 54231, 54230, 54001).unwrap();
        c.mods.push(ModRef { name: "custom-dats".into(), enabled: true, ..Default::default() });
        c.select_profile(&live, "a".into());
        assert!(c.mods[0].enabled);
        c.select_profile(&test, "b".into());
        assert!(!c.mods[0].enabled);
        let mut restored: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        restored.select_profile(&live, "a".into());
        assert!(restored.mods[0].enabled);
    }

    #[test]
    fn server_profiles_switch_on_one_host_without_reusing_files_or_trust() {
        let mut c = Config { game_dir: "original".into(), ..Default::default() };
        let live = ServerProfile::new("Live", "ff.example", 54231, 54230, 54001).unwrap();
        let test = ServerProfile::new("Test", "FF.example", 55231, 55230, 55001).unwrap();
        c.select_profile(&live, "live".into());
        c.username = "one".into();
        c.trust_token = "live-only".into();
        c.remember_login();
        c.select_profile(&test, "test".into());
        assert_eq!(c.server_game_dir("ff.example"), Some(Path::new("test")));
        assert_eq!((c.auth_port, c.data_port, c.view_port), (55231, 55230, 55001));
        assert!(c.trust_token.is_empty() && c.accounts("ff.example").is_empty());
        c.username = "one".into();
        c.remember_login();
        let mut restored: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        restored.select_profile(&live, "live".into());
        assert_eq!(restored.ffxi_dir(), Path::new("live").join("FINAL FANTASY XI"));
        assert_eq!(restored.trust_token, "live-only");
        assert_eq!(restored.server_game_dir("ff.example"), Some(Path::new("live")));
        assert_eq!(restored.game_dir, Path::new("original"));
        restored.select_retail();
        assert_eq!(restored.ffxi_dir(), Path::new("original").join("FINAL FANTASY XI"));
        assert!(restored.trust_token.is_empty());
    }
}
