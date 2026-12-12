class_name ElfMn1
extends Node3D
## Attach to a Node3D at the virtual screen plane. The viewer is on local +Z.
## The game keeps its main camera. This node owns a second window and the bridge.

signal tracking_changed(locked: bool)
signal stopped
signal device_error(message: String)
@export_file var bridge_executable: String
@export var bridge_arguments: PackedStringArray = []
@export var screen_index := 1
## Total eye separation in millimeters. Zero follows the tracked length.
@export var ipd_mm := 0.0
@export_range(0.0, 1.0) var depth := 1.0
@export_range(0.0, 0.1, 0.001) var optical_guard := 0.0
@export_range(-0.5, 0.5, 0.001) var phase_offset_cycles := 0.0
## Negative values keep the model's color correction.
@export_range(-1.0, 1.0, 0.001) var leakage_gain := -1.0
@export_range(0.01, 10000.0) var screen_height := 2.0
@export var near_clip := 0.01
@export var far_clip := 1000.0

var _child: Dictionary
## Time from the helper request to consumption by Godot, excluding sensor
## processing, USB transit before the request and subsequent presentation.
var bridge_age_usec := 0

# A single background reader owns the nonblocking pipe. The renderer only
# copies the newest complete packet, never a backlog of earlier positions.
class PoseReader:
	extends RefCounted
	var mutex := Mutex.new()
	var thread := Thread.new()
	var stopping := false
	var latest := PackedByteArray()
	var sent := 0
	var channel: FileAccess

	func open(pipe: FileAccess) -> Error:
		channel = pipe
		sent = Time.get_ticks_usec()
		return thread.start(_pump)

	func _pump() -> void:
		var packet := PackedByteArray()
		var requested := 0
		while true:
			mutex.lock()
			var done := stopping
			mutex.unlock()
			if done:
				return
			if requested == 0:
				requested = Time.get_ticks_usec()
				channel.store_8(63)
				channel.flush()
				OS.delay_usec(300)
			packet.append_array(channel.get_buffer(129 - packet.size()))
			if packet.size() < 129:
				OS.delay_usec(1000)
				continue
			mutex.lock()
			latest = packet
			sent = requested
			mutex.unlock()
			packet = PackedByteArray()
			requested = 0
			OS.delay_usec(3000)

	func close() -> void:
		mutex.lock()
		stopping = true
		mutex.unlock()
		if thread.is_started():
			thread.wait_to_finish()
		# EOF releases the Rust camera session even after a partial reply.
		channel.close()

var _reader: PoseReader
var _eyes: Array[Camera3D] = []
var _surface := ShaderMaterial.new()
var _window: Window
var _locked := false

func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	if screen_index < 0 or screen_index >= DisplayServer.get_screen_count() or DisplayServer.screen_get_size(screen_index) != Vector2i(3840,2160):
		_fail("Select an extended 3840×2160 screen in the ElfMn1 inspector.")
		return
	if bridge_executable.is_empty() or near_clip <= 0.0 or far_clip <= near_clip:
		_fail("Set the SDK bridge executable and valid camera clipping distances.")
		return
	_window = Window.new()
	_window.visible = false
	_window.force_native = true
	_window.borderless = true
	_window.unresizable = true
	_window.size = Vector2i(3840,2160)
	_window.position = DisplayServer.screen_get_position(screen_index)
	_window.close_requested.connect(stop)
	add_child(_window)
	_surface.shader = preload("elf_mn1.gdshader")
	for i in 2:
		var vp := SubViewport.new()
		vp.size = Vector2i(1080,2160)
		vp.world_3d = get_world_3d()
		vp.render_target_update_mode = SubViewport.UPDATE_DISABLED
		add_child(vp)
		var eye := Camera3D.new()
		eye.keep_aspect = Camera3D.KEEP_HEIGHT
		vp.add_child(eye)
		eye.make_current()
		_eyes.append(eye)
		_surface.set_shader_parameter("left_eye" if i == 0 else "right_eye", vp.get_texture())
	var rect := ColorRect.new()
	rect.size = Vector2(3840,2160)
	rect.material = _surface
	_window.add_child(rect)
	_child = OS.execute_with_pipe(ProjectSettings.globalize_path(bridge_executable), bridge_arguments, false)
	if _child.is_empty():
		_fail("Could not launch the ELF-MN1 bridge.")
		return
	_reader = PoseReader.new()
	if _reader.open(_child["stdio"]) != OK:
		_fail("Could not start the ELF-MN1 pose reader.")

func _process(_delta: float) -> void:
	if _reader == null:
		return
	if not OS.is_process_running(_child["pid"]):
		var errors: FileAccess = _child["stderr"]
		_fail("ELF-MN1 bridge exited. " + errors.get_buffer(4096).get_string_from_utf8())
		return
	_reader.mutex.lock()
	var packet := _reader.latest
	var requested := _reader.sent
	_reader.mutex.unlock()
	bridge_age_usec = Time.get_ticks_usec() - requested
	if bridge_age_usec > 15000000:
		_fail("ELF-MN1 bridge timed out.")
		return
	var active := not packet.is_empty() and packet[0] == 1 and bridge_age_usec <= 250000
	if active:
		_draw_pair(packet.slice(1).to_float32_array())
		if _reader == null:
			return
	if active != _locked:
		_locked = active
		tracking_changed.emit(_locked)

func _draw_pair(v: PackedFloat32Array) -> void:
	var mid := Vector3(v[8], v[9], v[10])
	var scale_mm := screen_height/v[1]
	var axis := Vector3(v[5]-v[2], v[6]-v[3], v[7]-v[4])
	if ipd_mm != 0.0:
		if not is_finite(ipd_mm) or ipd_mm < 25.0 or ipd_mm > 100.0 or axis.is_zero_approx():
			_fail("Set IPD to zero for tracking or 25 to 100 mm for a fixed separation.")
			return
		axis = axis.normalized()*ipd_mm
	var half_span := axis*(0.5*clampf(depth, 0.0, 1.0))
	if mid.z <= abs(half_span.z):
		_fail("Eye position is behind the panel.")
		return
	for i in 2:
		var pos := (mid + (-half_span if i == 0 else half_span))*scale_mm
		var eye := _eyes[i]
		eye.global_transform = global_transform.orthonormalized().translated_local(pos)
		var k := near_clip/pos.z
		eye.set_frustum(screen_height*k, -Vector2(pos.x,pos.y)*k, near_clip, far_clip)
		var vp := eye.get_viewport() as SubViewport
		vp.render_target_update_mode = SubViewport.UPDATE_ONCE
	v[17] += clampf(phase_offset_cycles, -0.5, 0.5)
	if leakage_gain >= 0.0:
		v[19] = minf(leakage_gain, 1.0)
	v[30] = clampf(optical_guard, 0.0, 0.1)
	for i in 6:
		var j := 8 + 4*i
		_surface.set_shader_parameter(["viewer_gap","material_params","lattice","map_a","map_b","map_c"][i], Vector4(v[j],v[j+1],v[j+2],v[j+3]))
	if not _window.visible:
		_window.show()
		_window.position = DisplayServer.screen_get_position(screen_index)

func _fail(reason: String) -> void:
	push_error(reason)
	stop()
	device_error.emit(reason)

func stop() -> void:
	var was_running := _reader != null
	set_process(false)
	if _reader != null:
		_reader.close()
		_reader = null
	_child.clear()
	if is_instance_valid(_window):
		_window.hide()
	if _locked:
		_locked = false
		tracking_changed.emit(false)

	if was_running:
		stopped.emit()

func _exit_tree() -> void:
	stop()
