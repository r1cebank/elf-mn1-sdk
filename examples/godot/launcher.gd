extends Node
## F5 opens a picker. No camera or USB connection until Start.
var screens := OptionButton.new()
var bridge := LineEdit.new()
var hint := Label.new()
var start_button := Button.new()
var form := VBoxContainer.new()

func _ready() -> void:
	form.position = Vector2(26, 22)
	form.custom_minimum_size.x = 468
	form.add_theme_constant_override("separation", 10)
	add_child(form)
	var title := Label.new()
	title.text = "ELF-MN1     /     Tracked cubes"
	title.add_theme_font_size_override("font_size", 24)
	form.add_child(title)
	screens.add_item("Select the extended Sony display")
	for i in DisplayServer.get_screen_count():
		var size := DisplayServer.screen_get_size(i)
		if size == Vector2i(3840,2160):
			screens.add_item("Screen %d    •    3840 × 2160" % i, i+1)
	form.add_child(screens)
	var caption := Label.new()
	caption.text = "Path to godot_bridge"
	form.add_child(caption)
	var binary := "godot_bridge.exe" if OS.get_name() == "Windows" else "godot_bridge"
	for base in ["res://", "res://../../target/release/examples/", OS.get_executable_path().get_base_dir()]:
		var path := ProjectSettings.globalize_path(base.path_join(binary)).simplify_path()
		if FileAccess.file_exists(path):
			bridge.text = path
			break
	bridge.placeholder_text = "Choose a trusted local executable"
	form.add_child(bridge)
	hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	hint.custom_minimum_size = Vector2(460,65)
	hint.text = "Start activates the camera for 90 seconds. Face the Sony and compare the cubes with the white frame."
	form.add_child(hint)
	start_button.text = "Start tracked demo"
	start_button.pressed.connect(_start)
	form.add_child(start_button)

func _start() -> void:
	if screens.selected <= 0:
		hint.text = "Select an extended 3840 × 2160 Sony display first."
		return
	if not FileAccess.file_exists(bridge.text):
		hint.text = "Build the Rust helper and enter its full path."
		return
	var args := PackedStringArray([str(screens.get_selected_id()-1),bridge.text,"90"])
	form.hide()
	var demo := preload("demo.gd").new()
	add_child(demo)
	demo.start(args)
