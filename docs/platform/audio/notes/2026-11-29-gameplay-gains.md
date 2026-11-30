# Gameplay sound gains

Retail evidence for the [sound table mixer feed](../../../rewrites/sim-sound/sound-instances.md#mixer-feed).

## 2026-11-29

Compared commit `4bc2f582c` with the Xbox disc using `target/play/h2 disasm <address> <instruction-count>`. The figures below are calculated distance losses before the channel gain and the final DirectSound clamp. They use a positioned point source, with no distance override or inversion.

| Example | Inner / outer (world units) | At 2 units | At 10 units |
|---|---|---:|---:|
| Lockout battle rifle, fire burst | 2 / 35 | 0 dB | −16.39 dB |
| Footstep | 0.9 / 10 | −8.05 dB | −64 dB |
| Local ambience with a 5-unit cutoff | 0.9 / 5 | −9.65 dB | −64 dB |
| In-world unit dialogue | 3 / 20 | 0 dB | −15.07 dB |

For a disc sound, select each distance independently from its playback row or class at `0x124fc0` and `0x125010`. For the Lockout battle rifle, use playback row 66. Disassemble 90 instructions at `0x12ac20` to follow the clamped inner radius across the stack adjustment at `0x12ad06`. At 10 units the battle rifle’s linear distance gain is `(2/10) × (25/33)`. Convert that gain with `0x2197f0`.

| Change inspected | Retail evidence | Effect on audibility at the inspected commit |
|---|---|---|
| Class, mix bins and master (`82aaef9e9`, `c542417cd`) | `0x1251e0` mixes the scale bounds in linear amplitude and adds the class, duck and source terms in dB. `0x128eb3` adds the signed permutation gain. `0x2af7c2` dispatches the flat panner. | Admission and dry trims belong outside the common gain. Selecting the wrong flat panner could lose the dry signal. Reading the flat panner for a positioned voice could mute that voice on a read fault. |
| Duck and cinematic fade (`82aaef9e9`, `11ac3fdd5`) | `0x127010` evaluates the duck slots. `0x125b98` releases a stale sound pause and rebases the clock. `0x126baf` restores unity outside the campaign fade path. | The duck test change has no runtime effect. A stale pause could hold a low master or delay a duck’s release. |
| Distance and submix (`20f1ce2ca`, `1df94ef43`) | `0x12ad1a` divides the inner radius by distance beyond that radius. `0x129c4d` selects the gain stage. `0x220b29` configures the DirectSound submix with zero rolloff. | The outer-radius numerator over-amplified ordinary distant sounds. World units agree throughout and DirectSound applies unity distance gain. |
| Listener (`0ca4690d8`) | The effect tick at `0x18c07f` and the sound frame at `0x125c1e` both call `0x127400`. `0x1281da` chooses a listener per source. | Skipping the frame refresh could leave world sounds without an active ear or at the wrong distance. In split screen, the first active camera could be out of earshot while another was nearby. Flat sounds bypass this distance path. |
| Flush and reader lifetime (`026a2e880`, `26ca4f829`) | New-map init is `0x125690`. Old-map disposal calls stop at `0x1258cb`, which flushes at `0x12660e`. A selective revert tests bit 6 for cinematic music at `0x126588`. A finished sound releases its channel at `0x12734b`. | Queued starts could reopen old voices after the flush and consume the host’s 128 slots. The reversed exemption affected cinematic music. A played-out track drains its own queued packets. |
