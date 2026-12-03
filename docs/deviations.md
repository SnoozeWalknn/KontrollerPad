# Deviations from the official app

| Behavior | JS location | Our behavior | Test |
|---|---|---|---|
| `ga` classifies reply op 240/241 as `undefined` (reads `fa.Download`/`fa.DownloadAck`, absent from `fa`) | prettified ~11635 | `ReplyKind::Download` / `DownloadAck` | `reply_parity::classify_matches_official_ga` |
| `ga` returns `undefined` for the audio-ack shape (`t.ReadAudioAck` on a string, not `fa.ReadAudioAck`) | prettified ~11648 | `ReplyKind::ReadAudioAck` | `reply_parity::classify_matches_official_ga` |
| `getWriteProfileCommand`/`getRefreshProfileCommandByOffset` accept ranges past the bank image | prettified 11228-11266 | `write_range`/`refresh_range` panic when `offset + len > image_len` | `forbidden::write_past_image_end_panics` |
| `getSwitchProfileCommand` accepts any bank, including Light (32) | prettified 11194 | `switch_profile` takes `SwitchTarget` (Profile/Shift); Light is unrepresentable | compile-time |
