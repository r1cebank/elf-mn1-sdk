# Godot 4 desktop

Use the same game world in two eye viewports and a separate native output window. The main camera and game simulation stay in the project. Tested with Godot 4.6.3 on macOS. The included node uses [nonblocking process pipes](https://docs.godotengine.org/en/stable/classes/class_os.html#class-os-method-execute-with-pipe) and [Camera3D frustums](https://docs.godotengine.org/en/stable/classes/class_camera3d.html#class-camera3d-method-set-frustum).

## Try the tracked cubes

**Editor**. Build the helper with the first command below. Import `examples/godot/project.godot` into Godot, disable game embedding and press F5. Select the Sony, confirm the local helper path and click **Start tracked demo**. The picker searches the project folder, the SDK release build and the directory next to an exported executable. If you have a custom target directory, paste the full path. Connect both USB data and video before launch.

**Command line**. From the SDK root, replace `godot` with your Godot executable and `1` with the extended panel's index in Godot. On Windows use the helper's .exe path. Pass an absolute executable path.

```sh
cargo build --locked --release --features serial --example godot_bridge
godot --path examples/godot --script cubes.gd -- 1 "$PWD/target/release/examples/godot_bridge" 90
```

An optional fourth argument after the duration sets total eye separation in millimeters. Omit it to use tracking. Both launch paths use `demo.gd`.

This starts the camera and exits after 90 seconds. A status window remains on the main display. Face the Sony. The portrait output appears after tracking locks. Compare the orange foreground cube to the white frame at the panel plane, the mint cube at the center and the blue cube behind the frame. The scene uses full measured separation and a 0.045-cycle optical guard. For less disparity, reduce `rig.depth` or move the cube centers toward local z = 0 in `cubes.gd`. The fixed-pose bridge check below is only useful at its assumed eye position.

## Add the node to a game

1. Build the helper from the SDK checkout with `cargo build --release --features serial --example godot_bridge`. The executable is in `target/release/examples/` with an .exe suffix on Windows.
2. Copy `elf_mn1.gd` and `elf_mn1.gdshader` together into your project. Add a Node3D and attach the script. Place it at the desired screen plane. Positive local Z faces the viewer. Keep its scale at one and set **Screen Height** in game units. A cube at local z = 0.2 with height 0.3 works with a screen height of 2.
3. Set **Bridge Executable** to the built executable path. For exports, ship a platform-specific executable outside the PCK with execute permission. Set the path before adding the node to the tree, for example with `OS.get_executable_path().get_base_dir().path_join("godot_bridge")`. Include your normal signing steps for the target platform.
4. Choose **Screen Index** using Godot's own screen order. Use an extended 3840×2160 output at 60 Hz. Keep the game window on another monitor. Disable editor game embedding if it intercepts the extra window.
5. Add `--static` to **Bridge Arguments** for a centered 400 mm test without the camera. Remove it for live tracking. Optional command and event port names go after that flag as separate entries. Adjust **Depth** from 0 to 1 while the game runs.

In the inspector, **IPD mm** at zero follows the tracker. A value of 25–100 fixes the total eye separation while retaining the measured eye axis. Depth scales the result. **Phase Offset Cycles** adds a software offset to the factory phase origin. **Leakage Gain** below zero leaves color compensation at its default. Zero disables compensation. The bridge also accepts `--raw` to bypass stabilization and `--lead-ms` followed by an integer from 0 to 60. Set bridge arguments before adding the node.

Keep the helper and scripts on the same SDK revision. Set **Optical Guard** to 0.045 to try reducing double edges without reducing stereo depth. Set it to zero for the original response. Larger values may dim stereo edges.

Connect `tracking_changed`, `stopped` and `device_error` for UI. A background reader keeps only the newest complete reply, including while the tree is paused. The game thread never waits for the pipe during drawing. Read `bridge_age_usec` to measure elapsed time from requesting that reply to using it in Godot. Camera processing, previous USB transit and later presentation add further latency. On stale data it stops updating the two eye textures. Call `stop()` or remove the node to close the child and camera. Create a fresh node after reconnecting a device.

The helper runs as a child with private stdin/stdout, no server or network port. Each ASCII question mark requests 129 bytes. The first byte indicates validity. The remaining bytes are 32 little-endian floats containing panel width and height, left and right XYZ in millimeters, then the six vectors from `Optics::uniforms()`. Invalid snapshots contain zeros. Any other request or EOF closes the session. The bridge never sends image data. Use only your own trusted executable.
