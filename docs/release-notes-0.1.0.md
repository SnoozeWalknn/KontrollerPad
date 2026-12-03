# KontrollerPad 0.1.0

**Private build: contains GameSir artwork.** This release and the repository are
private. Do not share the binary.

## What works

- Cyclone 2 only, through the 2.4 GHz dongle in XInput mode (`3537:100B`). If
  only `3537:0575` shows up, the dongle is alone or the pad is asleep: press
  Home.
- The USB cable is also supported (`3537:101D` and `3537:1053`), but it is
  untested on this pad.
- Editing the four profiles, the Shift layer and the lights.
- Saving only the changes you make, each checked by reading it back.
- A backup of each profile before its first write in every connection, under
  `$XDG_DATA_HOME/kontrollerpad/backups/` (`~/.local/share/kontrollerpad/backups/` by
  default), restorable from Settings.
- `kontrollerpad --demo` to try the app without a controller.

Not included: firmware updates. Use the official app for those.

## Install

From the release tarball, unpack it and run:

```sh
./install.sh
```

From a source checkout:

```sh
cargo build --release --locked -p kontrollerpad
packaging/install.sh
```

`install.sh` installs `kontrollerpad` to `~/.local/bin` and the launcher and icon to
`~/.local/share`, then prints the udev commands to run with `sudo`, like these:

```sh
sudo install -Dm644 70-gamesir.rules /etc/udev/rules.d/70-gamesir.rules
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Unplug and replug the dongle afterwards. `uninstall.sh` (in the tarball or `packaging/`) removes what
`install.sh` installed and keeps your backups. On Arch, `makepkg -si` builds
and installs a package from the `v0.1.0` tag, udev rule included.

## Differences from the official app

| Behavior | JS location | Our behavior | Test |
|---|---|---|---|
| `ga` classifies reply op 240/241 as `undefined` (reads `fa.Download`/`fa.DownloadAck`, absent from `fa`) | prettified 11627-11630 | `ReplyKind::Download` / `DownloadAck` | `reply_parity::classify_matches_official_ga` |
| `ga` returns `undefined` for the audio-ack shape (`t.ReadAudioAck` on a string, not `fa.ReadAudioAck`) | prettified 11647 | `ReplyKind::ReadAudioAck` | `reply_parity::classify_matches_official_ga` |
| `getWriteProfileCommand`/`getRefreshProfileCommandByOffset` accept ranges past the bank image | prettified 11228-11266 | `write_range`/`refresh_range` panic when `offset + len > image_len` | `forbidden::write_past_image_end_panics` |
| `getSwitchProfileCommand` accepts any bank, including Light (32) | prettified 11199-11201 | `switch_profile` takes `SwitchTarget` (Profile/Shift); Light is unrepresentable | compile-time (the type has no Light variant) |
| C2 `ReadCurrentProfileAck` switches to Profile 1 when the pad reports Shift or an id above 4 | prettified 12358-12372 | `SessionEvent::CurrentProfile` reports Shift as-is and never switches; an id that is no bank is reported as `Failed` | `session::current_profile_shift_is_not_forced` |
| `receive` dequeues the in-flight frame on any classified reply, and `putDataToProfile` places read data by the reply's own offset | prettified 11378-11391, 12391-12401 | A reply completes the in-flight frame only if it matches it: op 5/17 by bank, offset and length, op 6 only for a write or switch, op 10/12 only for their reads; anything else is dropped | `session::foreign_replies_are_ignored` |
| The send queue gives up after 11 sends (`sendCnt > 10`), drops only that frame, and while loading clears the whole queue after the second failure (`loadProfileFailed`) | prettified 11464-11506 | `Failed` after 10 sends; the rest of that request is dropped and the next request goes out | `session::resend_after_200ms_and_fail_after_10_sends`, `session::failure_moves_on_to_the_next_request` |
| `O` splits firmware strings into UTF-16 units, so an astral character becomes two lone surrogates | prettified 5659-5661, 10841-10845 | Each half becomes U+FFFD (a Rust `String` cannot hold a lone surrogate) | `reply_parity::fw_versions_match_official_resolve_fw_version` |
| `fromModel` re-encodes the whole profile on every save; `L`/`D` snap every motor intensity to 0/25/50/75/100 | prettified 5649-5654, 10573-10576, 10629-10632 | An edit rewrites only its field's bytes, so untouched motors keep their stored intensity; `Value::Motor` shows the stored byte. An edited motor is stored in the official 25 % steps | `fidelity::motor_values_are_not_snapped_by_other_edits` |
| Turbo speed is shown as 0 while `turbo_en` is clear, and every save then writes speed 0 | prettified 5404-5406, 5569-5570 | A disabled turbo keeps its stored speed unless that key's turbo is edited | `fidelity::disabled_turbo_speed_survives_other_edits` |
| `Pn.getButtonKey` drops mapping codes it does not know, so every save writes them as 0 (and zeroes the codes of a disabled mapping) | prettified 5408-5415, 5571-5576 | Mapping bytes stay as read unless that key's mapping is edited; `Value::KeyMap` lists unknown codes as `KeyCode`s | `fidelity::unknown_mapping_values_survive_other_edits` |
| A name over 32 UTF-8 bytes is cut to 31 bytes, possibly mid-character, and the image becomes 679 bytes, shifting every later field | prettified 10766-10777 | The name is cut at the last character boundary within 32 bytes and zero-padded; the image stays 680 bytes | `fidelity::long_utf8_name_truncates_on_char_boundary` |
| `on.trim` and `on.utf8BytesToStr` rewrite the stored name on every save: surrounding whitespace and NULs go, invalid UTF-8 becomes U+FFFD (3 bytes each, which can push the name past 32 bytes) | prettified 9665, 9694-9707, 10694-10697 | The name bytes stay as read unless the name is edited; display trims as the official app does | `fidelity::stored_name_survives_other_edits` |
| Flag bytes are read from bit 0 and every save writes them back as 0 or 1 (audio and extend flags, `turbo_en`, `map_en`, `toggle_en`) | prettified 5428, 5571-5577, 10579-10599, 10635-10646 | Flag bytes stay as read unless that flag is edited | `fidelity::flag_bytes_survive_other_edits` |
| Every save re-encodes both macro blocks: reserved status bits are dropped, a step count over 30 becomes 30, steps of a disabled macro and unknown step keys become 0 | prettified 5435-5458, 5582-5605, 5724-5753 | Macro bytes stay as read unless that paddle's macro is edited | `fidelity::macro_block_survives_other_edits` |
| The 30th macro step has no delay bytes, so the official decode shows its delay as `NaN` | prettified 5704-5721, 5453 | The 30th step's delay reads as 0 and is ignored on write | `fidelity::last_macro_step_has_no_delay` |
| Every save re-encodes the curve points of both sticks, both triggers and both motion modes through whole percentages of the deadzone, so stored points drift by rounding, and writes the fixed end points as (0, 0) and (255, 255) | prettified 5331-5364, 5521-5547 | Curve bytes stay as read unless that input's curve or deadzone is edited; a deadzone edit re-encodes only the axis whose range changed | `fidelity::untouched_curve_does_not_drift` |
| Every save sets `stick_en`, `dead_en`, `linear_module_en` and `map_en`, writing the defaults the app shows for a disabled module (deadzone 5/100/0/100, default curve and output); a deadzone edit also switches on a default curve | prettified 5314-5398, 5508-5565, 5623-5648 | Disabled modules stay disabled unless that module is edited; editing a module enables it, and a deadzone edit leaves a disabled curve alone | `fidelity::disabled_flags_stay_disabled` |
| `active_axis` is rewritten from `orientation` on every save; a byte with neither low bit set (0 on a reset pad) shows as that number and is saved as 2 (orientation 0) or 0 | prettified 5493-5507, 5632-5648 | `active_axis` stays as read unless the orientation is edited | `fidelity::motion_axis_survives_other_edits` |
| `stick_square`, `x_flip`, `y_flip` and `quick_trigger_status` are normalized on every save (to 0/1, and to 0 or 0x80 plus the mode bit) | prettified 5373-5386, 5466-5477, 5485, 5552-5553, 5615-5621, 5623-5631 | These bytes stay as read unless that field is edited | `fidelity::analog_flag_bytes_survive_other_edits` |
| `Pn.getButtonKey` drops wheel and motion trigger-key codes it does not know, so every save writes them as 0 | prettified 5387-5394, 5500, 5554-5562, 5634 | The codes stay as read unless that field is edited; `Wheel` and `Value::Key` hold them as `KeyCode`s | `fidelity::unknown_analog_codes_survive_other_edits` |
| A deadzone narrowed past a curve point encodes that point as a number outside 0..=255, and an empty range as `Infinity` (or `NaN`, written as 0) | prettified 5536-5547, 9646-9660 | The point is clamped to 0 or 255; an empty range with the point on it stores 0 | `fidelity::curve_points_clamp_to_the_deadzone` |
| When `dead_en` is clear and `linear_module_en` is set, `s` shows the default deadzone (5/100/0/100) while `u` reads curve percentages against the raw disabled `dead_module` bytes | prettified 5314-5361 | `CurvePoint::percent` and `encode_deadzone` both use `Deadzone::OFF` (5/100/0/100) while `dead_en` is clear | `fidelity::disabled_deadzone_reencodes_curve_from_defaults` |
| `va.fromModel(va.fromBytes(img))` re-encodes the whole 635-byte Light image on every save: `ConfigIndex > 3` becomes 0, wire speed `> 20` becomes 20 (`Z`), brightness `> 100` becomes 100, and `AudioReactiveMode`/`RaiseWakeUp` flag bytes normalize to 0 or 1 | prettified 6105-6162, 11713-11780 | `LightProfile::apply` rewrites only the edited field's bytes, so untouched slots, `ConfigIndex`, flags and `ReservedData` stay as read | `light_parity::untouched_lossy_light_bytes_survive_other_edits` |
| `lumen/src/gamesir.rs` describes the 4-byte slot header at `1 + s*0x7C` as `[type, 0x05, param, brightness]` with 4 slots, whereas official `va` defines `[KeyFrameCount, EffectCount, inverted Speed (20 - speed), Brightness]` across 5 slots plus a 14-byte tail (`621..635`) | prettified 6105-6153, 11723-11776 | Official `va` layout wins; `KeyFrameCount == 1` (`SOLID_KIND`) agrees with `lumen`'s `type 0x01 = solid`, slot stride `0x7C` (124 bytes), and 5 zones × 8 frames | `light_parity::lumen_layout_agrees` |
