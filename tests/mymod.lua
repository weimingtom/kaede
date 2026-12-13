-- mymod.lua: a simple module loaded through `require` (returns a table)
local M = { greeting = "hello" }

function M.add(a, b)
  return a + b
end

return M
