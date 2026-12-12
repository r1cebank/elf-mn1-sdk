extends SceneTree
## --script cubes.gd -- SCREEN BRIDGE [SECONDS [IPD_MM]]
func _initialize() -> void:
	var demo := preload("demo.gd").new()
	root.add_child(demo)
	demo.start.call_deferred(OS.get_cmdline_user_args())
