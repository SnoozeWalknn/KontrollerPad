# Deviations from the official app

| Behavior | JS location | Our behavior | Test |
|---|---|---|---|
| `ga` classifies reply op 240/241 as `undefined` (reads `fa.Download`/`fa.DownloadAck`, absent from `fa`) | prettified ~11635 | `ReplyKind::Download` / `DownloadAck` | `reply_parity::classify_matches_official_ga` |
| `ga` returns `undefined` for the audio-ack shape (`t.ReadAudioAck` on a string, not `fa.ReadAudioAck`) | prettified ~11648 | `ReplyKind::ReadAudioAck` | `reply_parity::classify_matches_official_ga` |
| `getWriteProfileCommand`/`getRefreshProfileCommandByOffset` accept ranges past the bank image | prettified 11228-11266 | `write_range`/`refresh_range` panic when `offset + len > image_len` | `forbidden::write_past_image_end_panics` |
| `getSwitchProfileCommand` accepts any bank, including Light (32) | prettified 11194 | `switch_profile` takes `SwitchTarget` (Profile/Shift); Light is unrepresentable | compile-time |
| C2 `ReadCurrentProfileAck` switches to Profile 1 when the pad reports Shift or an id above 4 | prettified 12358-12372 | `SessionEvent::CurrentProfile` reports Shift as-is and never switches; an id that is no bank is reported as `Failed` | `session::current_profile_shift_is_not_forced` |
| `receive` dequeues the in-flight frame on any classified reply, and `putDataToProfile` places read data by the reply's own offset | prettified 11378-11391, 12391-12401 | A reply completes the in-flight frame only if it matches it: op 5/17 by bank, offset and length, op 6 only for a write or switch, op 10/12 only for their reads; anything else is dropped | `session::foreign_replies_are_ignored` |
| The send queue gives up after 11 sends (`sendCnt > 10`), drops only that frame, and while loading clears the whole queue after the second failure (`loadProfileFailed`) | prettified 11464-11506 | `Failed` after 10 sends; the rest of that request is dropped and the next request goes out | `session::resend_after_200ms_and_fail_after_10_sends`, `session::failure_moves_on_to_the_next_request` |
| `O` splits firmware strings into UTF-16 units, so an astral character becomes two lone surrogates | prettified 5659-5661, 10841-10845 | Each half becomes U+FFFD (a Rust `String` cannot hold a lone surrogate) | `reply_parity::fw_versions_match_official_resolve_fw_version` |
