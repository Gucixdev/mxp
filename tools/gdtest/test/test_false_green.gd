extends SceneTree
# False green: a runtime error inside a helper aborts only the helper. The script goes on,
# prints FAILS=0 and exits 0, as cpp/test/state_buffers.gd does when its C++ class is missing.
func check_buffers() -> int:
	var missing = null
	missing.no_such_method()
	return 0

func _init() -> void:
	var fails := check_buffers()
	print("FAILS=%d" % fails)
	quit(0)
