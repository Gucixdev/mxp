extends SceneTree
# Passes: asserts hold, prints a result, quits 0.
func _init() -> void:
	var fails := 0
	if 1 + 1 != 2:
		fails += 1
	print("FAILS=%d" % fails)
	quit(fails)
