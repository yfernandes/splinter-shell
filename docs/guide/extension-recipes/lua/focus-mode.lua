-- Workspace 9 is for focus: turn the shell's focus mode on there, and off again when you leave.
subscribe("hyprland.active_workspace", function(workspace)
  command("ui.set", { key = "focus_mode", value = workspace.id == 9 })
end)
