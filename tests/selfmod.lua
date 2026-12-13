-- selfmod.lua: a module that requires itself (tests loop detection)
local self = require("selfmod")
return { self = self }
