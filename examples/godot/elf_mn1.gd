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
@export_range(0.0, 1.0) var depth := 1.0
@export_range(0.0, 0.1, 0.001) var optical_guard := 0.0
@export_range(0.01, 10000.0) var screen_height := 2.0
@export var near_clip := 0.01
@export var far_clip := 1000.0

var _child: Dictionary
var _channel: FileAccess
var _packet := PackedByteArray()
var _eyes: Array[Camera3D] = []
var _surface := ShaderMaterial.new()
var _window: Window
var _locked := false
var _sent := 0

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
	_channel = _child["stdio"]
	_request()

func _request() -> void:
	_sent = Time.get_ticks_msec()
	_channel.store_8(63)
	_channel.flush()

func _process(_delta: float) -> void:
	if _channel == null:
		return
	if not OS.is_process_running(_child["pid"]):
		var errors: FileAccess = _child["stderr"]
		_fail("ELF-MN1 bridge exited. " + errors.get_buffer(4096).get_string_from_utf8())
		return
	_packet.append_array(_channel.get_buffer(129 - _packet.size()))
	if _packet.size() < 129:
		if Time.get_ticks_msec() - _sent > 15000:
			_fail("ELF-MN1 bridge timed out.")
		return
	var active := _packet[0] == 1 and Time.get_ticks_msec() - _sent <= 250
	if active:
		var data := _packet.slice(1).to_float32_array()
		_draw_pair(data)
	if active != _locked:
		_locked = active
		tracking_changed.emit(_locked)
	_packet.clear()
	if _channel != null:
		_request()

func _draw_pair(v: PackedFloat32Array) -> void:
	var mid := Vector3(v[8], v[9], v[10])
	var scale_mm := screen_height/v[1]
	for i in 2:
		var j := 2 + 3*i
		var pos := mid.lerp(Vector3(v[j], v[j+1], v[j+2]), clampf(depth, 0.0, 1.0))*scale_mm
		var eye := _eyes[i]
		eye.global_transform = global_transform.orthonormalized().translated_local(pos)
		var k := near_clip/pos.z
		eye.set_frustum(screen_height*k, -Vector2(pos.x,pos.y)*k, near_clip, far_clip)
		var vp := eye.get_viewport() as SubViewport
		vp.render_target_update_mode = SubViewport.UPDATE_ONCE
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
	var was_running := _channel != null
	set_process(false)
	if _channel != null:
		_channel.store_8(33)
		_channel.flush()
		_channel.close()
		_channel = null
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
