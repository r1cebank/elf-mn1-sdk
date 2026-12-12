extends Node3D
## Both the editor launcher and command line use this world.
var rig
var cubes: Array[MeshInstance3D] = []
var status: Label
var duration := 90.0
var start_ms := 0
var locked := false
var started := false

func start(args: PackedStringArray) -> void:
	if args.size() < 2 or args.size() > 4 or not args[0].is_valid_int():
		printerr("Expected SCREEN BRIDGE [SECONDS [IPD_MM]]")
		get_tree().quit(1)
		return
	if args.size() >= 3:
		duration = args[2].to_float()
		if not is_finite(duration) or duration <= 0.0:
			printerr("Duration must be positive.")
			get_tree().quit(1)
			return
	Engine.max_fps = 60
	get_window().title = "ELF-MN1   /   Godot"
	status = Label.new()
	status.position = Vector2(26, 32)
	status.add_theme_font_size_override("font_size", 18)
	add_child(status)
	_tracking(false)
	var light := DirectionalLight3D.new()
	light.rotation_degrees = Vector3(-40, -32, 0)
	light.light_energy = 1.35
	add_child(light)
	for side in [-1, 1]:
		_box(Vector3(0.45*side,0,0),Vector3(0.005,1.86,0.004),Color("bce5ff"))
		_box(Vector3(0,0.93*side,0),Vector3(0.905,0.005,0.004),Color("bce5ff"))
	for i in range(-10,11):
		_box(Vector3(0,i*0.15,-0.8),Vector3(3,0.0015,0.002),Color("173352"))
		_box(Vector3(i*0.15,0,-0.8),Vector3(0.0015,3,0.002),Color("173352"))
	var colors := [Color("ff792f"), Color("33efc1"), Color("558cff")]
	var centers := [Vector3(-0.025,0.51,0.59),Vector3(0.09,0,0),Vector3(-0.04,-0.53,-0.56)]
	for i in 3:
		var size := 0.254 + 0.026*i
		var cube := _box(centers[i],Vector3.ONE*size,colors[i],true)
		cube.rotation = Vector3(0.45,0.4+i,0.16)
		cubes.append(cube)
	rig = preload("elf_mn1.gd").new()
	rig.screen_index = args[0].to_int()
	rig.bridge_executable = args[1]
	if args.size() == 4:
		var ipd := args[3].to_float()
		if not args[3].is_valid_float() or not is_finite(ipd) or ipd < 25.0 or ipd > 100.0:
			printerr("Expected total IPD between 25 and 100 mm.")
			rig.free()
			get_tree().quit(1)
			return
		rig.ipd_mm = ipd
	rig.depth = 1.0
	rig.optical_guard = 0.045
	rig.tracking_changed.connect(_tracking)
	rig.device_error.connect(func(message): printerr(message); get_tree().quit(1))
	add_child(rig)
	rig.stopped.connect(func(): get_tree().quit())
	start_ms = Time.get_ticks_msec()
	started = true

func _box(center: Vector3, size: Vector3, color: Color, shaded := false) -> MeshInstance3D:
	var box := MeshInstance3D.new()
	var mesh := BoxMesh.new()
	mesh.size = size
	box.mesh = mesh
	box.position = center
	var mat := StandardMaterial3D.new()
	mat.albedo_color = color
	if shaded:
		mat.emission_enabled = true
		mat.emission = color
		mat.emission_energy_multiplier = 0.33
		mat.roughness = 0.32
	else:
		mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	box.material_override = mat
	add_child(box)
	return box

func _tracking(active: bool) -> void:
	locked = active
	var label := "Tracking active" if active else "Face the Sony to start tracking"
	print(label, " at ", Time.get_ticks_msec(), " ms")
	status.text = label + "\n\nOrange in front   •   Mint at the screen\nBlue behind the frame"

func _process(delta: float) -> void:
	if not started:
		return
	var elapsed := (Time.get_ticks_msec()-start_ms)/1000.0
	if locked:
		for i in cubes.size():
			cubes[i].rotation.y += (0.39 + 0.07*i)*delta
			cubes[i].rotation.x = 0.46 + 0.20*sin(0.7*elapsed+i)
	if elapsed >= duration:
		rig.stop()
		get_tree().quit()
