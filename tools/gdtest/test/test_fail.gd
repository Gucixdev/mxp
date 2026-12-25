extends SceneTree
# Fails the honest way: reports the mismatch and quits 1.
func _init() -> void:
	print("FAIL: expected 2, got 3")
	quit(1)
