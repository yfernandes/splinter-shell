-- Say so, through the notify plugin, when workspace 9 comes up.
subscribe("hyprland.active_workspace", function(workspace)
  if workspace.id == 9 then
    command("ext.notify.send", { summary = "In a meeting", body = "Focus mode on." })
  end
end)
