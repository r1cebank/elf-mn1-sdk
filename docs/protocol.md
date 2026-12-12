# ELF-MN1 integration notes

The observations below come from one ELF-MN1 running firmware 01.02.00. Additional host interpretations are marked explicitly. Other Sony models may share command numbers with different meanings.

## USB and video

USB VID/PID is `054c:1023`. The descriptor may say `SR Display MN`. Query the model to verify the command channel. Two USB CDC ACM functions use 115200 baud, 8 data bits, no parity, one stop bit, no flow control.

| Channel | Control interface | Data interface | Bulk OUT / IN |
|---|---:|---:|---|
| Commands and replies | 0 | 1 | 01 / 84 |
| Notifications | 2 | 3 | 03 / 82 |

The two CDC data interfaces have 64-byte bulk endpoints. A reply can span transfers. Match both ports to the same physical device. Automatic pairing expects one complete pair. Confirm USB parentage manually for multiple or partially enumerated panels. On macOS choose the callout nodes under `/dev/cu.*`. Linux may need permission to open the ACM nodes. Windows might expose COM ports without interface metadata. In those cases supply the port names explicitly. Rediscover on reconnect.

For video, use an extended DisplayPort desktop and a 3840 × 2160 physical framebuffer at 60 Hz. The tested panel was upright with the camera above it. OS logical resolution may differ. The validated Mac compositor used top-down optical rows and RGB subpixel offsets [2, 1, 0]. Rendering depends on the lens calibration, temperature and per-eye view geometry. A working USB session alone cannot produce glasses-free stereo.

## Wire format

All command IDs, selectors and byte values below are hexadecimal. Payload lengths and offsets described as counts are decimal.

| Byte | Meaning |
|---|---|
| 0 | Sync 59, with a verified 5a exception for logging |
| 1 | Payload length + 6 |
| 2 | Version 01 |
| 3 | Group 00 request, 01 reply, 02 notification |
| 4 | Item |
| 5 | Request action 00 read or 01 write, reply 41 success |
| 6 | Payload length, maximum 249 |
| 7 onward | Payload, then sum of bytes 1 through the last payload byte modulo 256 |

The tracking status request is `59 07 01 00 30 00 01 ff 38`. The idle reply is `59 07 01 01 30 41 01 00 7b`. Use one in-flight command per device. There is no request counter. A late reply can resemble the next transaction for the same item. After a transport error discard stale state and revalidate the connection.

## Command reference

The SDK's commands module indexes each request by (item, action). Its COMMANDS table and offline commands example include all 76 forms identified across Windows 3.0.0.10220 and iOS 3.0.0.11040. The Windows runtime and OpenXR server had 72 forms, iOS had 23, and 19 overlapped. Co labels refer to a related device family. The evidence column describes the tested panel, independent of the host's encoder.

- Replied means a matching success frame arrived. Measured reply sizes include the payload only.
- Silent means zero bytes in the two-second windows. Tests compared idle and active tracking and used 00 and ff for most items. The RGB selectors stayed within 00–02 for red, green and blue.
- HostOnly means there was no confirmed reply in the hardware survey. Treat these as reference data. The catalog includes persistent settings and resets. Their effects on this model are unverified.

The same item can have different functions by action or model. Read 17 returns logging data on this unit, while write 17 appears in a related model's color-space code. Both 59 and 5a read prefixes produced the same 5a logging reply. Item 2c is described by the host as seven bytes with a terminator added locally. Its meaning is unknown. The logo support check in the Windows runtime compares a key locally, so it cannot establish firmware support.

The Link API uses argument ff for these reads except calibration and the special logging frame. All 14 getters below answered on the tested display.

| Item | Link method | Reply or interpretation |
|---|---|---|
| 01 | serial_number | Unsigned 24-bit little-endian |
| 02 | region_code | One raw byte, region mapping unknown |
| 03 | firmware_version | NUL-terminated string |
| 04 | product_name | 13 bytes, padded ELF-MN1 |
| 09 | temperature | Three bytes. Last two are signed big-endian, decoded in half-degree steps |
| 0a | board_id | Seven bytes. ASCII digits on the tested panel |
| 0f | brightness | One byte, 0–30 |
| 17 | logging_data | 28 bytes, interpretation provisional. Exact 5a query and 5a reply supported |
| 1b | audio_volume | One byte, 0–30 |
| 2d | dimensions | Two little-endian 32-bit values and two raw bytes. Use calibration for mm |
| 30 | tracking_status | Idle 00 or streaming 01. Reading refreshes the stream |
| 3b | boot_mode_raw | One byte. Meaning unknown |
| 3d | calibration | Five 128-byte pages. Wire selectors 0000, 0080, 0100, 0180, 0200 |
| 40 | panel_mode | One byte. Application video observed as 00 |

The Windows calibration builder uses little-endian offsets. In addition to the SDK selectors above, 8000, 0001, 8001 and 0002 matched the corresponding pages on this unit. The Windows startup path reads offsets 0x80, 0x180, 0x200 and 0x100 after starting tracking. Neither 29 nor 2c answered after this sequence, immediately after tracking stop or following automatic expiry.

Camera start (20) and stop (2f) use action 01, argument ff and acknowledgement ff. Brightness (0f) and volume (1b) writes use a single level byte and acknowledge ff. Readback can lag by about 100 ms. The SDK retries the read only. The source-selection command (40, argument 00) follows host evidence and changes the active input.

Of 40 read commands identified in related host binaries, 26 were silent on this panel. Logo (29) and an unknown string getter (2c) stayed silent after Windows-style startup, camera timeout, and settings queries. No such getters are exposed on Link. Avoid testing unknown writes.

## Tracking and calibration

Notifications use group 02 and action 01. Item 3a has 32 payload bytes. The first six little-endian signed 32-bit integers are right XYZ followed by left XYZ, in sixteenths of a millimeter. Two unsigned little-endian 32-bit counters follow. The frame count restarts with tracking. Device ticks advanced at about 1 ms each and can span sessions. Handle wraparound and dropped samples. Startup records can contain the text Long range. The volume event 3f layout comes from host code and its hardware trigger is unconfirmed.

The raw API preserves zero coordinates, which can mean no viewer. The calibrated API applies the row-major affine matrix at calibration offset 0x100 to [y, -x, z, 1]. It accepts positive depth, horizontal eye separation of 25–100 mm and limited vertical/depth differences. Coordinates are panel-relative millimeters. Apply your own freshness and smoothing policy. A valid pose in a buffered stream can still be stale.

Calibration fields are little-endian and sometimes unaligned. Full and half optical blocks begin at 0x80 and 0x91. The lens count starts at 0x180, pitch at 0x199, physical panel size at 0x1a1, lens parameters at 0x1a9 and vertical correction at 0x200. Read the calibration for the attached panel. Do not distribute another unit's data. For a custom compositor set the interleave parameters' height to the drawable height and subpixel_width to three times its pixel width. Check GPU struct packing for your backend.

## Troubleshooting

- Video but no serial ports can indicate missing USB data connectivity. Check both channels before starting the camera.
- A timeout with eye records but no usable pairs can mean the viewer is out of range. Center the face roughly 35–50 cm from the upright panel. A camera without records calls for checking channel assignment, port ownership and status.
- A frozen stream after a pause can indicate missed keepalives. Keep the I/O loop separate from animation playback.
- Distorted or doubled video can result from scaling, mirroring or reversed optical rows. Verify physical pixel output before changing calibration assumptions.
