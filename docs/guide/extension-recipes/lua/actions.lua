-- Actions that other programs can start. Each is a `ui.*` key that `splinter-shell ctl` or a key
-- bind changes, and this file reacts to it.

-- `ui.dnd` holds the wanted state of do not disturb, so seeing the same value twice does no harm.
-- Flip it with: splinter-shell ctl cmd ui.toggle '{"key":"dnd"}'
subscribe("ui.dnd", function(wanted)
  command("notifications.set_dnd", { enabled = wanted == true })
end)

-- `ui.cycle_density` is an action: every change means "go to the next one". A reload replays the
-- last value once, and that must not count, so the file notes now whether there is one to skip.
local densities = { "full", "compact", "hidden" }
local replayed = state.get("ui.cycle_density") ~= nil

subscribe("ui.cycle_density", function()
  if replayed then
    replayed = false
    return
  end
  local current = state.get("ui.density") or densities[1]
  local index = 0
  for i, name in ipairs(densities) do
    if name == current then index = i end
  end
  command("ui.set", { key = "density", value = densities[index % #densities + 1] })
end)
