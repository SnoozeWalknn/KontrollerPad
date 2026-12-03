//! Pure UI-independent application state machine (`AppModel`) for `kontrollerpad`.
//!
//! Consumes [`DeviceEvent`]s from `gamesir-hid` and [`UiMsg`]s from the frontend, returning
//! [`Command`]s to dispatch to the device worker. Keeps staged edits per bank, enforces protocol
//! invariants (fidelity rule, deadzone-before-curve ordering, keymap/macro/light bounds), and
//! never switches the active profile unless requested by the user.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use gamesir_hid::{BackupDir, Command, DeviceEvent, PadInfo, SavePhase, bank_from_backup_path};
use gamesir_proto::bank::{Bank, Slot, SwitchTarget};
use gamesir_proto::commands::Paddle;
use gamesir_proto::image::Image;
use gamesir_proto::key_state::{ButtonSet, KeyState};
use gamesir_proto::light::{FRAMES, LightField, LightProfile, LightValue, SLOTS, Zone};
use gamesir_proto::profile::{
    Analog, Audio, Button, Curve, CurvePoint, Deadzone, Extend, FieldId, HairTrigger, KeyCode,
    MAX_MAP_KEYS, MAX_STEPS, Macro, MotionKind, Motor, Output, Profile, Stick, Trigger, Value,
    Wheel,
};
use gamesir_proto::session::SessionEvent;

/// Vibration test duration, as in the official app.
const VIBRATE_PREVIEW_DURATION: Duration = Duration::from_millis(1000);
/// Fallback motor intensity when both grip motors are set to 0 during a vibration test.
const VIBRATE_FALLBACK_INTENSITY: u8 = 50;
/// Wired USB product IDs for the Cyclone 2 (R4).
const USB_PIDS: [u16; 2] = [0x101D, 0x1053];
/// Official `Va` default output codes (prettified `main.pretty.js` line 11878).
const OUTPUT_LEFT_STICK: u8 = 1;
const OUTPUT_RIGHT_STICK: u8 = 2;
/// Official `Pn.getKeyMapValue("NC")` code for unassigned motion trigger key (line 12040).
const KEY_NC: KeyCode = KeyCode(255);
/// Official `D(3)` motor default intensity from `resetProfile` (lines 12106–12111, 5650).
const DEFAULT_MOTOR_INTENSITY: u8 = 75;

/// Navigation pages in the `kontrollerpad` window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Buttons,
    Sticks,
    Triggers,
    Vibration,
    Lights,
    Motion,
    Audio,
    Settings,
}

impl Page {
    /// All pages in sidebar navigation order.
    pub const ALL: [Page; 8] = [
        Page::Buttons,
        Page::Sticks,
        Page::Triggers,
        Page::Vibration,
        Page::Lights,
        Page::Motion,
        Page::Audio,
        Page::Settings,
    ];
}

/// Which subset of the active profile [`UiMsg::Reset`] stages back to official C2 defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResetScope {
    Mapping,
    Sticks,
    Motion,
    All,
}

/// Identifier of one staged edit (R3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StagedField {
    Profile(Bank, FieldId),
    Light(LightField),
}

/// Typed value of one staged edit (R3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagedValue {
    Profile(Value),
    Light(LightValue),
}

/// Messages produced by the GUI layer and fed into [`AppModel::on_ui`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiMsg {
    SelectPage(Page),
    SelectButton(Button),
    Edit(FieldId, Value),
    EditLight(LightField, LightValue),
    Reset(ResetScope),
    Revert,
    Save,
    SwitchProfile(SwitchTarget),
    BackToLast,
    Vibrate,
    ToggleLight(bool),
    Focus(bool),
    Restore(PathBuf),
    SetMacroRecord { paddle: Paddle, on: bool },
}

/// Human-readable connection label derived from the USB product ID (R4).
pub fn connection_label_for_pid(pid: Option<u16>) -> &'static str {
    match pid {
        None => "Controller disconnected",
        Some(p) if USB_PIDS.contains(&p) => "Connected by USB cable",
        Some(_) => "Connected by 2.4 GHz dongle",
    }
}

/// Pure application state for `kontrollerpad`.
#[derive(Clone, Debug)]
pub struct AppModel {
    page: Page,
    active_bank: Bank,
    profile_known: bool,
    last_bank: Option<Bank>,
    selected_button: Option<Button>,
    images: HashMap<Bank, Image>,
    staged: Vec<(StagedField, StagedValue)>,
    pending_saves: HashMap<Bank, (Image, Vec<(StagedField, StagedValue)>)>,
    pending_restores: HashSet<Bank>,
    save_phase: Option<(Bank, SavePhase)>,
    save_batch: Option<SaveBatch>,
    last_saved_count: Option<usize>,
    connect_error: Option<String>,
    save_error: Option<String>,
    session_error: Option<String>,
    key_state: Option<KeyState>,
    firmware: Option<(String, String)>,
    holders: Vec<(u32, String)>,
    device: Option<PadInfo>,
    backup_dir: Option<BackupDir>,
}

impl Default for AppModel {
    fn default() -> Self {
        Self {
            page: Page::Buttons,
            active_bank: Bank::Profile(slot_one()),
            profile_known: false,
            last_bank: None,
            selected_button: None,
            images: HashMap::new(),
            staged: Vec::new(),
            pending_saves: HashMap::new(),
            pending_restores: HashSet::new(),
            save_phase: None,
            save_batch: None,
            last_saved_count: None,
            connect_error: None,
            save_error: None,
            session_error: None,
            key_state: None,
            firmware: None,
            holders: Vec::new(),
            device: None,
            backup_dir: None,
        }
    }
}

impl AppModel {
    /// Records that a controller has attached to the worker.
    pub fn on_connect(&mut self, info: PadInfo) {
        self.device = Some(info);
        self.holders.clear();
        self.key_state = None;
        self.firmware = None;
        self.session_error = None;
        self.pending_saves.clear();
        self.pending_restores.clear();
        self.save_batch = None;
        self.save_phase = None;
    }

    /// Processes a [`DeviceEvent`] from the background worker.
    ///
    /// Never emits [`Command::Switch`] (even when the pad reports `CurrentProfile(Bank::Shift)`).
    pub fn on_device(&mut self, ev: DeviceEvent) -> Vec<Command> {
        match ev {
            DeviceEvent::Session(session_ev) => self.handle_session_event(session_ev),
            DeviceEvent::Holders(holders) => {
                self.holders = holders;
            }
            DeviceEvent::SaveProgress { bank, phase } => {
                return self.handle_save_progress(bank, phase);
            }
            DeviceEvent::Disconnected => {
                // A save cut short never reads "Saved"; staged edits stay, and the worker re-reads
                // every bank on the next connect.
                let interrupted =
                    self.is_saving() && !matches!(self.save_phase, Some((_, SavePhase::Failed(_))));
                if interrupted {
                    let bank = self
                        .save_phase
                        .as_ref()
                        .map_or(self.active_bank, |(b, _)| *b);
                    let err = DISCONNECTED_DURING_SAVE.to_owned();
                    self.save_error = Some(err.clone());
                    self.save_phase = Some((bank, SavePhase::Failed(err)));
                }
                self.device = None;
                self.key_state = None;
                self.holders.clear();
                self.pending_saves.clear();
                self.pending_restores.clear();
                self.save_batch = None;
            }
        }
        Vec::new()
    }

    /// Processes a [`UiMsg`] from the GUI and returns commands to send to the device worker.
    ///
    /// Save/Revert scope:
    /// - [`UiMsg::Save`] writes the active profile bank (if staged) and `Bank::Light` (if staged),
    ///   preserving staged edits on inactive profile banks without silently writing them.
    /// - [`UiMsg::Revert`] clears staged edits for the active profile bank and `Bank::Light`,
    ///   matching `Save` symmetrically while keeping other profile banks' staged edits intact.
    pub fn on_ui(&mut self, msg: UiMsg) -> Vec<Command> {
        match msg {
            UiMsg::SelectPage(page) => {
                self.page = page;
                Vec::new()
            }
            UiMsg::SelectButton(button) => {
                self.selected_button = Some(button);
                Vec::new()
            }
            UiMsg::Edit(field, value) => {
                self.clear_terminal_save_phase();
                self.stage_profile_edit(self.active_bank, field, value);
                Vec::new()
            }
            UiMsg::EditLight(field, value) => {
                self.clear_terminal_save_phase();
                self.stage_light_edit(field, value);
                Vec::new()
            }
            UiMsg::Reset(scope) => {
                self.clear_terminal_save_phase();
                self.reset_active_profile(scope);
                Vec::new()
            }
            UiMsg::Revert => {
                let active = self.active_bank;
                self.staged.retain(|(sf, _)| match sf {
                    StagedField::Profile(bank, _) => *bank != active,
                    StagedField::Light(_) => false,
                });
                self.clear_terminal_save_phase();
                self.save_error = None;
                Vec::new()
            }
            UiMsg::Save => self.build_save_commands(),
            UiMsg::SwitchProfile(target) => {
                self.clear_terminal_save_phase();
                let next_bank = target.bank();
                if next_bank != self.active_bank {
                    self.last_bank = Some(self.active_bank);
                    self.active_bank = next_bank;
                }
                self.profile_known = true;
                vec![Command::Switch(target)]
            }
            UiMsg::BackToLast => {
                self.clear_terminal_save_phase();
                let target = match self.last_bank {
                    Some(Bank::Profile(slot)) => SwitchTarget::Profile(slot),
                    _ => SwitchTarget::Profile(slot_one()),
                };
                let next_bank = target.bank();
                if next_bank != self.active_bank {
                    self.last_bank = Some(self.active_bank);
                    self.active_bank = next_bank;
                }
                self.profile_known = true;
                vec![Command::Switch(target)]
            }
            UiMsg::Vibrate => {
                let left = match self.effective_value(self.active_bank, FieldId::Motor(Motor::Left))
                {
                    Some(Value::Motor(v)) => v,
                    _ => DEFAULT_MOTOR_INTENSITY,
                };
                let right =
                    match self.effective_value(self.active_bank, FieldId::Motor(Motor::Right)) {
                        Some(Value::Motor(v)) => v,
                        _ => DEFAULT_MOTOR_INTENSITY,
                    };
                let (left, right) = if left == 0 && right == 0 {
                    (VIBRATE_FALLBACK_INTENSITY, VIBRATE_FALLBACK_INTENSITY)
                } else {
                    (left, right)
                };
                vec![Command::Vibrate {
                    left,
                    right,
                    duration: VIBRATE_PREVIEW_DURATION,
                }]
            }
            UiMsg::ToggleLight(on) => vec![Command::SetLightStatus { on, frame: 0 }],
            UiMsg::Focus(focused) => vec![Command::SetFocused(focused)],
            UiMsg::Restore(path) => {
                if let Some(bank) = bank_from_backup_path(&path) {
                    if self.is_bank_in_flight(bank) {
                        return Vec::new();
                    }
                    self.pending_restores.insert(bank);
                    self.save_error = None;
                }
                vec![Command::Restore(path)]
            }
            UiMsg::SetMacroRecord { paddle, on } => vec![Command::SetMacroRecord { paddle, on }],
        }
    }

    /// All currently staged edits across all banks (R3).
    pub fn staged(&self) -> &[(StagedField, StagedValue)] {
        &self.staged
    }

    /// Total number of staged edits across all banks.
    pub fn staged_count(&self) -> usize {
        self.staged.len()
    }

    /// Whether `bank` currently has at least one staged edit.
    pub fn has_staged(&self, bank: Bank) -> bool {
        self.staged.iter().any(|(sf, _)| match sf {
            StagedField::Profile(b, _) => *b == bank,
            StagedField::Light(_) => bank == Bank::Light,
        })
    }

    /// Number of staged edits that [`UiMsg::Save`] would write right now (active bank + Light).
    pub fn staged_count_for_save(&self) -> usize {
        self.staged
            .iter()
            .filter(|(sf, _)| match sf {
                StagedField::Profile(b, _) => *b == self.active_bank,
                StagedField::Light(_) => true,
            })
            .count()
    }

    /// Active ambient RGB color driving the window glow, overlaid with staged light edits.
    pub fn light_rgb(&self) -> [u8; 3] {
        let active_slot = match self.effective_light(LightField::ActiveSlot) {
            Some(LightValue::Byte(s)) if usize::from(s) < SLOTS => s,
            _ => 0,
        };

        // Prefer the most recently staged frame-0 RGB edit for the active slot so color dragging
        // updates the ambient glow immediately regardless of which zone was edited.
        for (sf, sv) in self.staged.iter().rev() {
            if let (
                StagedField::Light(LightField::Frame { slot, frame: 0, .. }),
                StagedValue::Light(LightValue::Rgb(rgb)),
            ) = (sf, sv)
                && *slot == active_slot
            {
                return *rgb;
            }
        }

        // Otherwise read frame 0 from the decoded Light bank (preferring grip/profile/home zones).
        if let Some(light) = self.light_profile() {
            const ZONE_ORDER: [Zone; 5] = [
                Zone::LeftGrip,
                Zone::RightGrip,
                Zone::Profile,
                Zone::Home,
                Zone::Unused,
            ];
            for zone in ZONE_ORDER {
                if let LightValue::Rgb(rgb) = light.get(LightField::Frame {
                    slot: active_slot,
                    frame: 0,
                    zone,
                }) && rgb != [0, 0, 0]
                {
                    return rgb;
                }
            }
            return [0, 0, 0];
        }

        // Fallback to live RGB reported in KeyState if available.
        if let Some(ks) = &self.key_state {
            for rgb in ks.rgb {
                if rgb != [0, 0, 0] {
                    return rgb;
                }
            }
        }

        [0, 0, 0]
    }

    /// Sentence-case label for the primary Save action button.
    pub fn save_label(&self) -> String {
        match &self.save_phase {
            Some((_, SavePhase::BackingUp | SavePhase::Writing(_))) => "Writing".to_owned(),
            Some((_, SavePhase::Checking)) => "Checking".to_owned(),
            Some((bank, SavePhase::Saved)) => format!("Saved to {}", bank_label(*bank)),
            Some((_, SavePhase::Failed(_))) => "Save failed".to_owned(),
            None => format!("Save to {}", bank_label(self.active_bank)),
        }
    }

    pub fn current_page(&self) -> Page {
        self.page
    }

    pub fn active_bank(&self) -> Bank {
        self.active_bank
    }

    pub fn selected_button(&self) -> Option<Button> {
        self.selected_button
    }

    pub fn save_phase(&self) -> Option<(Bank, &SavePhase)> {
        self.save_phase.as_ref().map(|(b, p)| (*b, p))
    }

    /// How many staged changes the last completed Save wrote (all of its banks together).
    pub fn last_saved_count(&self) -> Option<usize> {
        self.last_saved_count
    }

    /// Why the last attempt to open a present controller failed (e.g. the udev permission
    /// hint), until one opens.
    pub fn connect_error(&self) -> Option<&str> {
        self.connect_error.as_deref()
    }

    pub fn set_connect_error(&mut self, error: Option<String>) {
        self.connect_error = error;
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    pub fn last_session_error(&self) -> Option<&str> {
        self.session_error.as_deref()
    }

    pub fn is_saving(&self) -> bool {
        !self.pending_saves.is_empty()
            || !self.pending_restores.is_empty()
            || matches!(
                self.save_phase,
                Some((
                    _,
                    SavePhase::BackingUp | SavePhase::Writing(_) | SavePhase::Checking
                ))
            )
    }

    fn is_bank_in_flight(&self, bank: Bank) -> bool {
        self.pending_saves.contains_key(&bank) || self.pending_restores.contains(&bank)
    }

    pub fn image(&self, bank: Bank) -> Option<&Image> {
        self.images.get(&bank)
    }

    pub fn profile(&self, bank: Bank) -> Option<Profile> {
        if bank == Bank::Light {
            return None;
        }
        self.images.get(&bank).map(Profile::decode)
    }

    /// Returns the effective value of `field` on `bank`, overlaying staged edits on the base image.
    ///
    /// When `Deadzone(a)` is staged and `Curve(a)` is not staged, returns the curve as re-encoded
    /// against the staged deadzone so the UI stays consistent with what `Save` will write.
    pub fn effective_value(&self, bank: Bank, field: FieldId) -> Option<Value> {
        if bank == Bank::Light {
            return None;
        }
        if let Some(StagedValue::Profile(val)) = self.find_staged(StagedField::Profile(bank, field))
        {
            return Some(val.clone());
        }
        let base = self.images.get(&bank)?;
        if let FieldId::Curve(analog) = field
            && let Some(StagedValue::Profile(staged_dz)) =
                self.find_staged(StagedField::Profile(bank, FieldId::Deadzone(analog)))
        {
            let applied = Profile::apply(base, &[(FieldId::Deadzone(analog), staged_dz.clone())]);
            return Some(Profile::decode(&applied).get(field));
        }
        Some(Profile::decode(base).get(field))
    }

    pub fn light_profile(&self) -> Option<LightProfile> {
        self.images.get(&Bank::Light).map(LightProfile::decode)
    }

    /// Returns the effective value of a [`LightField`], overlaying staged edits on the Light bank.
    pub fn effective_light(&self, field: LightField) -> Option<LightValue> {
        if !light_field_in_bounds(field) {
            return None;
        }
        if let Some(StagedValue::Light(val)) = self.find_staged(StagedField::Light(field)) {
            return Some(*val);
        }
        self.light_profile().map(|lp| lp.get(field))
    }

    pub fn key_state(&self) -> Option<&KeyState> {
        self.key_state.as_ref()
    }

    pub fn firmware(&self) -> Option<(&str, &str)> {
        self.firmware
            .as_ref()
            .map(|(dev, dongle)| (dev.as_str(), dongle.as_str()))
    }

    pub fn holders(&self) -> &[(u32, String)] {
        &self.holders
    }

    pub fn connected(&self) -> bool {
        self.device.is_some()
    }

    pub fn device(&self) -> Option<&PadInfo> {
        self.device.as_ref()
    }

    /// Records where the worker writes this connection's pre-write backups.
    pub fn set_backup_dir(&mut self, dir: BackupDir) {
        self.backup_dir = Some(dir);
    }

    pub fn backup_dir(&self) -> Option<&BackupDir> {
        self.backup_dir.as_ref()
    }

    pub fn connection_label(&self) -> &'static str {
        connection_label_for_pid(self.device.as_ref().map(|d| d.pid))
    }

    fn handle_session_event(&mut self, ev: SessionEvent) {
        match ev {
            SessionEvent::ImageLoaded { bank, bytes } => {
                if let Ok(img) = Image::new(bank, bytes) {
                    self.images.insert(bank, img);
                }
            }
            SessionEvent::ImageRefreshed {
                bank,
                offset,
                bytes,
            } => {
                let start = usize::from(offset);
                if let Some(existing) = self.images.get(&bank) {
                    let end = start.saturating_add(bytes.len());
                    if end <= existing.bytes().len() {
                        let mut patched = existing.bytes().to_vec();
                        patched[start..end].copy_from_slice(&bytes);
                        if let Ok(updated) = Image::new(bank, patched) {
                            self.images.insert(bank, updated);
                        }
                    }
                } else if start == 0
                    && let Ok(img) = Image::new(bank, bytes)
                {
                    self.images.insert(bank, img);
                }
            }
            SessionEvent::Firmware { device, dongle } => {
                self.firmware = Some((device, dongle));
            }
            SessionEvent::CurrentProfile(bank) => {
                if bank == Bank::Light {
                    return;
                }
                if self.profile_known && bank != self.active_bank {
                    self.last_bank = Some(self.active_bank);
                }
                self.active_bank = bank;
                self.profile_known = true;
            }
            SessionEvent::KeyState(bytes) => {
                if let Some(parsed) = KeyState::parse(&bytes) {
                    let prev_pressed = self
                        .key_state
                        .as_ref()
                        .map_or(ButtonSet::EMPTY, |ks| ks.pressed);
                    if self.page == Page::Buttons
                        && let Some(newly_pressed) = parsed
                            .pressed
                            .iter()
                            .find(|&button| !prev_pressed.contains(button))
                    {
                        self.selected_button = Some(newly_pressed);
                    }
                    self.key_state = Some(parsed);
                }
            }
            SessionEvent::Failed { what } => {
                self.session_error = Some(what);
            }
            SessionEvent::WriteAcked { .. } | SessionEvent::Verified { .. } => {}
        }
    }

    fn handle_save_progress(&mut self, bank: Bank, phase: SavePhase) -> Vec<Command> {
        let batch_failed = self.save_batch.is_some_and(|b| b.failed);
        match &phase {
            SavePhase::BackingUp | SavePhase::Writing(_) | SavePhase::Checking => {
                // A failed half of a combined save stays on screen while the other half runs.
                if !batch_failed {
                    self.save_error = None;
                    self.save_phase = Some((bank, phase));
                }
                Vec::new()
            }
            SavePhase::Saved => {
                if let Some((saved_image, saved_entries)) = self.pending_saves.remove(&bank) {
                    self.images.insert(bank, saved_image);
                    self.staged.retain(|entry| !saved_entries.contains(entry));
                    if self.pending_saves.is_empty()
                        && let Some(batch) = self.save_batch.take()
                        && !batch.failed
                    {
                        self.save_error = None;
                        self.save_phase = Some((batch.label_bank, SavePhase::Saved));
                        self.last_saved_count = Some(batch.count);
                    }
                    Vec::new()
                } else {
                    self.save_error = None;
                    self.save_phase = Some((bank, SavePhase::Saved));
                    self.last_saved_count = None;
                    self.pending_restores.remove(&bank);
                    self.staged.retain(|(sf, _)| match sf {
                        StagedField::Profile(b, _) => *b != bank,
                        StagedField::Light(_) => bank != Bank::Light,
                    });
                    // Restore saves bypass `pending_saves` and do not emit `ImageLoaded`, so
                    // request a reread to synchronize `self.images[bank]` with the pad.
                    vec![Command::Reread(bank)]
                }
            }
            SavePhase::Failed(err) => {
                self.pending_saves.remove(&bank);
                self.pending_restores.remove(&bank);
                if let Some(batch) = &mut self.save_batch {
                    batch.failed = true;
                    if self.pending_saves.is_empty() {
                        self.save_batch = None;
                    }
                }
                self.save_error = Some(err.clone());
                self.save_phase = Some((bank, phase));
                Vec::new()
            }
        }
    }

    fn clear_terminal_save_phase(&mut self) {
        if matches!(
            self.save_phase,
            Some((_, SavePhase::Saved | SavePhase::Failed(_)))
        ) {
            self.save_phase = None;
        }
    }

    fn find_staged(&self, key: StagedField) -> Option<&StagedValue> {
        self.staged
            .iter()
            .find_map(|(sf, sv)| (*sf == key).then_some(sv))
    }

    fn remove_staged(&mut self, key: StagedField) {
        self.staged.retain(|(sf, _)| *sf != key);
    }

    fn upsert_staged(&mut self, key: StagedField, val: StagedValue) {
        // Move re-edited entries to the end so recency queries (e.g. `light_rgb`) follow
        // the most recently edited field/zone.
        self.staged.retain(|(sf, _)| *sf != key);
        self.staged.push((key, val));
    }

    fn stage_profile_edit(&mut self, bank: Bank, field: FieldId, value: Value) {
        if bank == Bank::Light {
            return;
        }
        let Some(value) = sanitize_profile_edit(field, value) else {
            return;
        };

        let prev_dz = if let FieldId::Deadzone(analog) = field {
            match self.effective_value(bank, FieldId::Deadzone(analog)) {
                Some(Value::Deadzone(dz)) => Some(dz),
                _ => None,
            }
        } else {
            None
        };

        let matches_base = self.images.get(&bank).is_some_and(|base| {
            let decoded = Profile::decode(base).get(field);
            match field {
                // Do not unstage Curve on raw equality if Deadzone is staged, because raw bytes
                // represent different percentages under the staged deadzone.
                FieldId::Curve(analog)
                    if self
                        .find_staged(StagedField::Profile(bank, FieldId::Deadzone(analog)))
                        .is_some() =>
                {
                    false
                }
                // Disabled HairTrigger only clears byte 0 on wire regardless of begin/end fields.
                FieldId::HairTrigger(_) => match (&decoded, &value) {
                    (Value::HairTrigger(b), Value::HairTrigger(v)) if !b.enabled && !v.enabled => {
                        true
                    }
                    _ => decoded == value,
                },
                _ => decoded == value,
            }
        });

        let key = StagedField::Profile(bank, field);
        if matches_base {
            self.remove_staged(key);
        } else {
            self.upsert_staged(key, StagedValue::Profile(value.clone()));
        }

        // N3: Keep any already-staged Curve(analog) consistent when Deadzone(analog) changes.
        if let (FieldId::Deadzone(analog), Value::Deadzone(new_dz), Some(old_dz)) =
            (field, value, prev_dz)
            && old_dz != new_dz
        {
            let curve_key = StagedField::Profile(bank, FieldId::Curve(analog));
            if let Some((_, StagedValue::Profile(Value::Curve(staged_curve)))) =
                self.staged.iter_mut().find(|(sf, _)| *sf == curve_key)
            {
                reencode_curve_for_deadzone(staged_curve, &old_dz, &new_dz);
            }
        }
    }

    fn stage_light_edit(&mut self, field: LightField, value: LightValue) {
        if !validate_light_edit(field, value) {
            return;
        }
        let matches_base = self
            .light_profile()
            .is_some_and(|lp| lp.get(field) == value);
        let key = StagedField::Light(field);
        if matches_base {
            self.remove_staged(key);
        } else {
            self.upsert_staged(key, StagedValue::Light(value));
        }
    }

    fn build_save_commands(&mut self) -> Vec<Command> {
        let mut cmds = Vec::new();
        let active = self.active_bank;

        let profile_edits = self.profile_edits_for_save(active);
        if !profile_edits.is_empty()
            && !self.is_bank_in_flight(active)
            && let Some(base) = self.images.get(&active).cloned()
        {
            let image = Profile::apply(&base, &profile_edits);
            let snapshot: Vec<(StagedField, StagedValue)> = profile_edits
                .iter()
                .map(|(f, v)| {
                    (
                        StagedField::Profile(active, *f),
                        StagedValue::Profile(v.clone()),
                    )
                })
                .collect();
            self.pending_saves.insert(active, (image.clone(), snapshot));
            cmds.push(Command::Save { image, base });
        }

        let light_edits = self.light_edits_for_save();
        if !light_edits.is_empty()
            && !self.is_bank_in_flight(Bank::Light)
            && let Some(base) = self.images.get(&Bank::Light).cloned()
        {
            let image = LightProfile::apply(&base, &light_edits);
            let snapshot: Vec<(StagedField, StagedValue)> = light_edits
                .iter()
                .map(|(f, v)| (StagedField::Light(*f), StagedValue::Light(*v)))
                .collect();
            self.pending_saves
                .insert(Bank::Light, (image.clone(), snapshot));
            cmds.push(Command::Save { image, base });
        }

        if !cmds.is_empty() {
            self.save_error = None;
            let banks: Vec<Bank> = cmds
                .iter()
                .filter_map(|cmd| match cmd {
                    Command::Save { image, .. } => Some(image.bank()),
                    _ => None,
                })
                .collect();
            let label_bank = if banks.contains(&active) {
                active
            } else {
                Bank::Light
            };
            let count = banks
                .iter()
                .filter_map(|b| self.pending_saves.get(b))
                .map(|(_, entries)| entries.len())
                .sum();
            self.save_batch = Some(SaveBatch {
                label_bank,
                count,
                failed: false,
            });
        }
        cmds
    }

    fn profile_edits_for_save(&self, bank: Bank) -> Vec<(FieldId, Value)> {
        let mut edits: Vec<(FieldId, Value)> = self
            .staged
            .iter()
            .filter_map(|(sf, sv)| match (sf, sv) {
                (StagedField::Profile(b, field), StagedValue::Profile(val)) if *b == bank => {
                    Some((*field, val.clone()))
                }
                _ => None,
            })
            .collect();
        // N3: Deadzone edits must run before Curve edits so curve bytes match the active deadzone.
        edits.sort_by_key(|(field, _)| matches!(field, FieldId::Curve(_)));
        edits
    }

    fn light_edits_for_save(&self) -> Vec<(LightField, LightValue)> {
        self.staged
            .iter()
            .filter_map(|(sf, sv)| match (sf, sv) {
                (StagedField::Light(field), StagedValue::Light(val)) => Some((*field, *val)),
                _ => None,
            })
            .collect()
    }

    fn reset_active_profile(&mut self, scope: ResetScope) {
        let bank = self.active_bank;
        if !self.images.contains_key(&bank) {
            return;
        }

        if matches!(scope, ResetScope::Mapping | ResetScope::All) {
            for button in Button::ALL {
                self.reset_field_if_diff(bank, FieldId::KeyMap(button), Value::KeyMap(Vec::new()));
                self.reset_field_if_diff(bank, FieldId::KeyTurbo(button), Value::Turbo(0));
                self.reset_field_if_diff(bank, FieldId::KeyToggle(button), Value::Bool(false));
            }
            for paddle in [Paddle::L4, Paddle::R4] {
                self.reset_field_if_diff(
                    bank,
                    FieldId::Macro(paddle),
                    Value::Macro(Macro::default()),
                );
            }
        }

        if matches!(scope, ResetScope::Sticks | ResetScope::All) {
            let stick_dz = Deadzone {
                begin: 10,
                end: 100,
                anti_begin: 0,
                anti_end: 100,
            };
            for stick in Stick::ALL {
                self.reset_field_if_diff(bank, FieldId::StickRaw(stick), Value::Bool(false));
                let kind = match stick {
                    Stick::Left => OUTPUT_LEFT_STICK,
                    Stick::Right => OUTPUT_RIGHT_STICK,
                };
                self.reset_field_if_diff(
                    bank,
                    FieldId::StickOutput(stick),
                    Value::Output(default_output(kind)),
                );
                self.reset_analog(bank, Analog::Stick(stick), stick_dz);
            }
        }

        if matches!(scope, ResetScope::Motion | ResetScope::All) {
            let motion_dz = Deadzone {
                begin: 10,
                end: 100,
                anti_begin: 0,
                anti_end: 100,
            };
            for motion in MotionKind::ALL {
                self.reset_field_if_diff(bank, FieldId::MotionActivation(motion), Value::Byte(0));
                self.reset_field_if_diff(bank, FieldId::MotionOrientation(motion), Value::Byte(0));
                self.reset_field_if_diff(bank, FieldId::MotionKey(motion), Value::Key(KEY_NC));
                let kind = match motion {
                    MotionKind::Aim => OUTPUT_LEFT_STICK,
                    MotionKind::Tilt => OUTPUT_RIGHT_STICK,
                };
                self.reset_field_if_diff(
                    bank,
                    FieldId::MotionOutput(motion),
                    Value::Output(default_output(kind)),
                );
                self.reset_analog(bank, Analog::Motion(motion), motion_dz);
            }
        }

        if matches!(scope, ResetScope::All) {
            let trigger_dz = Deadzone {
                begin: 5,
                end: 95,
                anti_begin: 0,
                anti_end: 100,
            };
            for trigger in Trigger::ALL {
                self.reset_analog(bank, Analog::Trigger(trigger), trigger_dz);
                if let Some(Value::HairTrigger(cur)) =
                    self.effective_value(bank, FieldId::HairTrigger(trigger))
                    && cur.enabled
                {
                    self.stage_profile_edit(
                        bank,
                        FieldId::HairTrigger(trigger),
                        Value::HairTrigger(HairTrigger {
                            enabled: false,
                            mode: 1,
                            begin: 1,
                            end: 100,
                        }),
                    );
                }
            }
            for motor in Motor::ALL {
                self.reset_field_if_diff(
                    bank,
                    FieldId::Motor(motor),
                    Value::Motor(DEFAULT_MOTOR_INTENSITY),
                );
            }
        }
    }

    fn reset_field_if_diff(&mut self, bank: Bank, field: FieldId, default: Value) {
        if self.effective_value(bank, field).as_ref() != Some(&default) {
            self.stage_profile_edit(bank, field, default);
        }
    }

    fn reset_analog(&mut self, bank: Bank, analog: Analog, default_dz: Deadzone) {
        let Some(Value::Deadzone(prev_dz)) = self.effective_value(bank, FieldId::Deadzone(analog))
        else {
            return;
        };
        let Some(Value::Curve(prev_curve)) = self.effective_value(bank, FieldId::Curve(analog))
        else {
            return;
        };
        let default_curve = default_curve_for(&default_dz);
        let curve_is_default = prev_curve.kind == default_curve.kind
            && prev_curve.curvature == default_curve.curvature
            && prev_curve.points.map(|p| p.percent(&prev_dz)) == [(25, 25), (50, 50), (75, 75)];

        if prev_dz != default_dz {
            self.stage_profile_edit(bank, FieldId::Deadzone(analog), Value::Deadzone(default_dz));
        }
        if !curve_is_default {
            self.stage_profile_edit(bank, FieldId::Curve(analog), Value::Curve(default_curve));
        } else if self
            .find_staged(StagedField::Profile(bank, FieldId::Curve(analog)))
            .is_some()
            && let Some(base) = self.images.get(&bank)
        {
            let decoded = Profile::decode(base);
            if let (Value::Deadzone(base_dz), Value::Curve(base_curve)) = (
                decoded.get(FieldId::Deadzone(analog)),
                decoded.get(FieldId::Curve(analog)),
            ) && base_curve.kind == default_curve.kind
                && base_curve.curvature == default_curve.curvature
                && base_curve.points.map(|p| p.percent(&base_dz)) == [(25, 25), (50, 50), (75, 75)]
            {
                self.remove_staged(StagedField::Profile(bank, FieldId::Curve(analog)));
            }
        }
    }
}

fn slot_one() -> Slot {
    Slot::new(1).expect("slot 1 is valid")
}

pub const DISCONNECTED_DURING_SAVE: &str = "The controller disconnected during the save";

/// The banks one Save wrote, reported to the user as a single save.
#[derive(Clone, Copy, Debug)]
struct SaveBatch {
    /// The bank the button names when done: the active profile, or Light for a light-only save.
    label_bank: Bank,
    /// Staged changes across every bank of the save.
    count: usize,
    failed: bool,
}

pub fn bank_label(bank: Bank) -> String {
    match bank {
        Bank::Profile(slot) => format!("Profile {}", slot.get()),
        Bank::Shift => "Shift".to_owned(),
        Bank::Light => "Light".to_owned(),
    }
}

fn default_output(kind: u8) -> Output {
    Output {
        kind,
        invert_x: false,
        invert_y: false,
        cross: 0,
        axis_ratio: 50,
        mouse_dpi: 50,
        wheel: Wheel {
            center: KeyCode::NONE,
            up: KeyCode::NONE,
            down: KeyCode::NONE,
            left: KeyCode::NONE,
            right: KeyCode::NONE,
        },
    }
}

fn default_curve_for(dz: &Deadzone) -> Curve {
    Curve {
        kind: 0,
        curvature: 100,
        points: [25, 50, 75].map(|p| CurvePoint::from_percent(p, p, dz)),
    }
}

fn reencode_curve_for_deadzone(curve: &mut Curve, old_dz: &Deadzone, new_dz: &Deadzone) {
    let x_changed = (old_dz.begin, old_dz.end) != (new_dz.begin, new_dz.end);
    let y_changed = (old_dz.anti_begin, old_dz.anti_end) != (new_dz.anti_begin, new_dz.anti_end);
    if !x_changed && !y_changed {
        return;
    }
    for point in &mut curve.points {
        let (px, py) = point.percent(old_dz);
        let mapped = CurvePoint::from_percent(px, py, new_dz);
        if x_changed {
            point.x = mapped.x;
        }
        if y_changed {
            point.y = mapped.y;
        }
    }
}

/// Validates that `value` matches `field`'s variant family and clamps `KeyMap`/`Macro` lengths
/// so `Profile::apply` can never panic under `panic = "abort"`.
fn sanitize_profile_edit(field: FieldId, value: Value) -> Option<Value> {
    match (field, value) {
        (FieldId::Name, v @ Value::Name(_)) => Some(v),
        (FieldId::Motor(_), v @ Value::Motor(_)) => Some(v),
        (FieldId::Audio(Audio::Enable), v @ Value::Bool(_)) => Some(v),
        (FieldId::Audio(a), v @ Value::Byte(_)) if a != Audio::Enable => Some(v),
        (FieldId::Extend(e), v @ Value::Bool(_))
            if !matches!(e, Extend::ShiftValue | Extend::ReportRate) =>
        {
            Some(v)
        }
        (FieldId::Extend(Extend::ShiftValue | Extend::ReportRate), v @ Value::Byte(_)) => Some(v),
        (FieldId::KeyMap(_), Value::KeyMap(mut keys)) => {
            keys.truncate(MAX_MAP_KEYS);
            Some(Value::KeyMap(keys))
        }
        (FieldId::KeyTurbo(_), v @ Value::Turbo(_)) => Some(v),
        (FieldId::KeyToggle(_), v @ Value::Bool(_)) => Some(v),
        (FieldId::Macro(_), Value::Macro(mut m)) => {
            m.steps.truncate(MAX_STEPS);
            Some(Value::Macro(m))
        }
        (FieldId::StickRaw(_), v @ Value::Bool(_)) => Some(v),
        (FieldId::Deadzone(_), v @ Value::Deadzone(_)) => Some(v),
        (FieldId::Curve(_), v @ Value::Curve(_)) => Some(v),
        (FieldId::StickOutput(_) | FieldId::MotionOutput(_), v @ Value::Output(_)) => Some(v),
        (FieldId::HairTrigger(_), v @ Value::HairTrigger(_)) => Some(v),
        (FieldId::MotionActivation(_) | FieldId::MotionOrientation(_), v @ Value::Byte(_)) => {
            Some(v)
        }
        (FieldId::MotionKey(_), v @ Value::Key(_)) => Some(v),
        _ => None,
    }
}

fn light_field_in_bounds(field: LightField) -> bool {
    match field {
        LightField::Kind(s)
        | LightField::EffectCount(s)
        | LightField::Speed(s)
        | LightField::Brightness(s) => usize::from(s) < SLOTS,
        LightField::Frame { slot, frame, .. } => {
            usize::from(slot) < SLOTS && usize::from(frame) < FRAMES
        }
        LightField::ActiveSlot
        | LightField::AudioReactive
        | LightField::UserEffectIndex
        | LightField::ProfileLed
        | LightField::RaiseWakeUp
        | LightField::StandbyTime => true,
    }
}

/// Validates bounds and variant family so `LightProfile::apply` can never panic.
fn validate_light_edit(field: LightField, value: LightValue) -> bool {
    if !light_field_in_bounds(field) {
        return false;
    }
    matches!(
        (field, value),
        (
            LightField::ActiveSlot
                | LightField::Kind(_)
                | LightField::EffectCount(_)
                | LightField::Speed(_)
                | LightField::Brightness(_)
                | LightField::UserEffectIndex
                | LightField::StandbyTime,
            LightValue::Byte(_)
        ) | (
            LightField::Frame { .. } | LightField::ProfileLed,
            LightValue::Rgb(_)
        ) | (
            LightField::AudioReactive | LightField::RaiseWakeUp,
            LightValue::Bool(_)
        )
    )
}
