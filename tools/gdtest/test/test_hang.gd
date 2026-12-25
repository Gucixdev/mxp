extends SceneTree
# Never calls quit(): the main loop runs until the runner kills it.
func _init() -> void:
	print("waiting")
