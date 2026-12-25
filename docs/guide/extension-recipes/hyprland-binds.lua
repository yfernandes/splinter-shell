-- In ~/.config/hypr/hyprland.lua, next to your other binds. Hyprland runs these commands with its
-- own PATH, so `splinter-shell` has to be on it.
local ctl = "splinter-shell ctl"

-- A core command, straight from the key: no shell code is involved.
hl.bind("SUPER + F9", hl.dsp.exec_cmd(ctl .. " cmd idle_inhibitor.toggle"))

-- Shell logic: the key changes a `ui.*` key and shell.lua does the rest.
hl.bind("SUPER + F10", hl.dsp.exec_cmd(ctl .. [[ cmd ui.toggle '{"key":"dnd"}']]))
hl.bind("SUPER + F11", hl.dsp.exec_cmd(ctl .. [[ cmd ui.toggle '{"key":"cycle_density"}']]))
