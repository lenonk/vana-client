//! The VR controllers (ours), through OpenXR actions: the game names what it wants ("the stick", "the trigger") and
//! suggests where each is on the controllers it knows; the runtime binds them to the controllers in use, and lets the
//! player rebind them (SteamVR's binding screen). Each frame `sync` reads both hands.

use anyhow::{Context, Result};
use openxr as xr;

/// What one hand's controller gives this frame. `lower` / `upper` are the face buttons: cross / circle on the right
/// PS VR2 Sense, square / triangle on the left (A / B and X / Y on others).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    pub active: bool,
    pub stick: [f32; 2],
    pub trigger: f32,
    pub squeeze: f32,
    pub click: bool,
    pub lower: bool,
    pub upper: bool,
    pub menu: bool,
    /// The aim (where the controller points: -Z of the pose) in the session's LOCAL space.
    pub aim: Option<xr::Posef>,
    /// Whether the aim's position is tracked, not the runtime's stand-in (orientation-only tracking).
    pub tracked: bool,
    /// The trigger is a pinch: the simple profile, which hand tracking gives (hands on a keyboard pinch).
    pub pinch: bool,
}

/// Both hands: left, right.
pub type State = [Hand; 2];

pub struct Controllers {
    set: xr::ActionSet,
    stick: xr::Action<xr::Vector2f>,
    trigger: xr::Action<f32>,
    squeeze: xr::Action<f32>,
    click: xr::Action<bool>,
    lower: xr::Action<bool>,
    upper: xr::Action<bool>,
    menu: xr::Action<bool>,
    aim: xr::Action<xr::Posef>,
    aims: [xr::Space; 2],
    hands: [xr::Path; 2],
    /// The controller type each hand is bound to, logged when it changes.
    profiles: [Option<String>; 2],
    /// When the aims were last logged (every few seconds, to check tracking from a player's log).
    logged: Option<std::time::Instant>,
    /// Where the eyes look (XR_EXT_eye_gaze_interaction), when the headset tracks them.
    gaze: Option<(xr::Action<xr::Posef>, xr::Space)>,
}

/// The eye gaze action, bound to the eye gaze profile.
fn eye_gaze(instance: &xr::Instance, set: &xr::ActionSet) -> Result<xr::Action<xr::Posef>> {
    let action = set.create_action("gaze", "Eye gaze", &[])?;
    let path = instance.string_to_path("/user/eyes_ext/input/gaze_ext/pose")?;
    let profile = instance.string_to_path("/interaction_profiles/ext/eye_gaze_interaction")?;
    instance.suggest_interaction_profile_bindings(profile, &[xr::Binding::new(&action, path)])?;
    log::info!("VR: eye gaze bound");
    Ok(action)
}

/// The PS VR2 Sense controllers' profile needs this extension (Monado's driver).
pub const PSVR2_EXT: &[u8] = b"XR_MNDX_psvr2_interaction\0";

/// The simple profile: hand tracking (a pinch is its select) or a basic controller.
const SIMPLE: &str = "/interaction_profiles/khr/simple_controller";

/// Per controller type: the profile and, per action, its paths (L / R mark one hand's).
const PROFILES: &[(&str, &[(&str, &[&str])])] = &[
    (
        "/interaction_profiles/mndx/pssense_controller_mndx",
        &[
            ("stick", &["/input/thumbstick"]),
            ("trigger", &["/input/trigger/value"]),
            ("squeeze", &["/input/squeeze/click"]),
            ("click", &["/input/thumbstick/click"]),
            ("lower", &["R/input/cross_mndx/click", "L/input/square_mndx/click"]),
            ("upper", &["R/input/circle_mndx/click", "L/input/triangle_mndx/click"]),
            ("menu", &["R/input/options_mndx/click", "L/input/share_mndx/click"]),
            ("aim", &["/input/aim/pose"]),
        ],
    ),
    (
        "/interaction_profiles/oculus/touch_controller",
        &[
            ("stick", &["/input/thumbstick"]),
            ("trigger", &["/input/trigger/value"]),
            ("squeeze", &["/input/squeeze/value"]),
            ("click", &["/input/thumbstick/click"]),
            ("lower", &["R/input/a/click", "L/input/x/click"]),
            ("upper", &["R/input/b/click", "L/input/y/click"]),
            ("menu", &["L/input/menu/click"]),
            ("aim", &["/input/aim/pose"]),
        ],
    ),
    (
        "/interaction_profiles/valve/index_controller",
        &[
            ("stick", &["/input/thumbstick"]),
            ("trigger", &["/input/trigger/value"]),
            ("squeeze", &["/input/squeeze/value"]),
            ("click", &["/input/thumbstick/click"]),
            ("lower", &["/input/a/click"]),
            ("upper", &["/input/b/click"]),
            ("aim", &["/input/aim/pose"]),
        ],
    ),
    (SIMPLE, &[("trigger", &["/input/select/click"]), ("menu", &["/input/menu/click"]), ("aim", &["/input/aim/pose"])]),
];

impl Controllers {
    /// The actions, their suggested bindings (`psvr2`: the Sense profile's extension is on; `gaze`: the eye gaze
    /// one's), attached to `session`.
    pub fn new<G: xr::Graphics>(
        instance: &xr::Instance,
        session: &xr::Session<G>,
        psvr2: bool,
        gaze: bool,
    ) -> Result<Self> {
        let set = instance.create_action_set("game", "Game", 0).context("creating the action set")?;
        let hands = [instance.string_to_path("/user/hand/left")?, instance.string_to_path("/user/hand/right")?];
        let stick = set.create_action("stick", "Stick", &hands)?;
        let trigger = set.create_action("trigger", "Trigger", &hands)?;
        let squeeze = set.create_action("squeeze", "Grip", &hands)?;
        let click = set.create_action("stick_click", "Stick press", &hands)?;
        let lower = set.create_action("lower", "Lower face button", &hands)?;
        let upper = set.create_action("upper", "Upper face button", &hands)?;
        let menu = set.create_action("menu", "Menu", &hands)?;
        let aim = set.create_action("aim", "Aim", &hands)?;
        for (profile, actions) in PROFILES {
            if profile.contains("/mndx/") && !psvr2 {
                continue;
            }
            let mut bindings = Vec::new();
            for (name, paths) in *actions {
                for p in *paths {
                    let sides: &[&str] = match p.as_bytes()[0] {
                        b'L' => &["left"],
                        b'R' => &["right"],
                        _ => &["left", "right"],
                    };
                    let p = p.trim_start_matches(['L', 'R']);
                    for side in sides {
                        let path = instance.string_to_path(&format!("/user/hand/{side}{p}"))?;
                        bindings.push(match *name {
                            "stick" => xr::Binding::new(&stick, path),
                            "trigger" => xr::Binding::new(&trigger, path),
                            "squeeze" => xr::Binding::new(&squeeze, path),
                            "click" => xr::Binding::new(&click, path),
                            "lower" => xr::Binding::new(&lower, path),
                            "upper" => xr::Binding::new(&upper, path),
                            "menu" => xr::Binding::new(&menu, path),
                            _ => xr::Binding::new(&aim, path),
                        });
                    }
                }
            }
            // A runtime that does not know a profile refuses it alone; the others still count.
            match instance.suggest_interaction_profile_bindings(instance.string_to_path(profile)?, &bindings) {
                Ok(()) => log::info!("VR: controller bindings for {profile}"),
                Err(e) => log::info!("VR: no bindings for {profile}: {e}"),
            }
        }
        let gaze = match gaze.then(|| eye_gaze(instance, &set)) {
            Some(Ok(a)) => Some(a),
            Some(Err(e)) => {
                log::info!("VR: no eye gaze: {e}");
                None
            }
            None => None,
        };
        session.attach_action_sets(&[&set]).context("attaching the actions")?;
        let gaze = match gaze.map(|a| a.create_space(session, xr::Path::NULL, xr::Posef::IDENTITY).map(|s| (a, s))) {
            Some(Ok(g)) => Some(g),
            Some(Err(e)) => {
                log::info!("VR: no eye gaze space: {e}");
                None
            }
            None => None,
        };
        let aims = [
            aim.create_space(session, hands[0], xr::Posef::IDENTITY)?,
            aim.create_space(session, hands[1], xr::Posef::IDENTITY)?,
        ];
        Ok(Self {
            set,
            stick,
            trigger,
            squeeze,
            click,
            lower,
            upper,
            menu,
            aim,
            aims,
            hands,
            profiles: [None, None],
            logged: None,
            gaze,
        })
    }

    /// Where the eyes look at `time` in `space` (the pose's -Z), after `sync`; None while they are not tracked.
    pub fn gaze<G: xr::Graphics>(
        &self,
        session: &xr::Session<G>,
        space: &xr::Space,
        time: xr::Time,
    ) -> Option<xr::Posef> {
        let (action, at) = self.gaze.as_ref()?;
        if !action.is_active(session, xr::Path::NULL).unwrap_or(false) {
            return None;
        }
        let l = at.locate(space, time).ok()?;
        l.location_flags.contains(xr::SpaceLocationFlags::ORIENTATION_TRACKED).then_some(l.pose)
    }

    /// Both hands now; the aims located in `space` at `time`. Nothing while the session has no focus.
    pub fn sync<G: xr::Graphics>(&mut self, session: &xr::Session<G>, space: &xr::Space, time: xr::Time) -> State {
        let mut out = State::default();
        if let Err(e) = session.sync_actions(&[xr::ActiveActionSet::new(&self.set)]) {
            log::warn!("VR: reading the controllers: {e}");
            return out;
        }
        let mut located_log = [None; 2];
        for (i, hand) in self.hands.into_iter().enumerate() {
            let b = |a: &xr::Action<bool>| a.state(session, hand).is_ok_and(|s| s.is_active && s.current_state);
            let f = |a: &xr::Action<f32>| {
                a.state(session, hand).ok().filter(|s| s.is_active).map_or(0.0, |s| s.current_state)
            };
            let stick = self.stick.state(session, hand).ok().filter(|s| s.is_active).map(|s| s.current_state);
            let posed = self.aim.is_active(session, hand).unwrap_or(false);
            let located = posed.then(|| self.aims[i].locate(space, time).ok()).flatten();
            located_log[i] = located.map(|l| (l.pose.position, l.location_flags));
            let aim = located
                .filter(|l| {
                    l.location_flags
                        .contains(xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID)
                })
                .map(|l| l.pose);
            let tracked = located.is_some_and(|l| l.location_flags.contains(xr::SpaceLocationFlags::POSITION_TRACKED));
            let profile = session
                .current_interaction_profile(hand)
                .ok()
                .filter(|p| *p != xr::Path::NULL)
                .and_then(|p| session.instance().path_to_string(p).ok());
            out[i] = Hand {
                active: posed || stick.is_some(),
                stick: stick.map_or([0.0; 2], |v| [v.x, v.y]),
                trigger: f(&self.trigger),
                squeeze: f(&self.squeeze),
                click: b(&self.click),
                lower: b(&self.lower),
                upper: b(&self.upper),
                menu: b(&self.menu),
                aim,
                tracked,
                pinch: profile.as_deref() == Some(SIMPLE),
            };
            if profile != self.profiles[i] {
                log::info!("VR: {} hand: {}", ["left", "right"][i], profile.as_deref().unwrap_or("no controller"));
                self.profiles[i] = profile;
            }
        }
        if self.logged.is_none_or(|t| t.elapsed().as_secs() >= 3) {
            self.logged = Some(std::time::Instant::now());
            let p = |l: Option<(xr::Vector3f, xr::SpaceLocationFlags)>| match l {
                Some((v, f)) => format!("at ({:.2}, {:.2}, {:.2}) flags {:#x}", v.x, v.y, v.z, f.into_raw()),
                None => "not located".into(),
            };
            log::info!("VR: aims: left {}, right {}", p(located_log[0]), p(located_log[1]));
        }
        out
    }
}

/// The hands as the pad gets them: a trigger the laser holds (pointing at the UI) is its click, and a pinch is never
/// the pad's (it would open a macro palette, L2 / R2, that takes the arrows).
pub fn for_pad(mut hands: State, laser: [bool; 2]) -> State {
    for (h, taken) in hands.iter_mut().zip(laser) {
        if taken || h.pinch {
            h.trigger = 0.0;
        }
    }
    hands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinch_never_reaches_the_pad() {
        let h = |trigger, pinch| Hand { active: true, trigger, pinch, ..Default::default() };
        let out = for_pad([h(1.0, true), h(1.0, false)], [false, false]);
        assert_eq!(out.map(|h| h.trigger), [0.0, 1.0]);
        // The laser on the UI takes a controller's trigger too.
        assert_eq!(for_pad([h(1.0, false), h(0.8, false)], [true, false]).map(|h| h.trigger), [0.0, 0.8]);
    }
}
