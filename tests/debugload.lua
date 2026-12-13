-- debugload.lua -- tests for the ported `debug' and `package' libraries.
--
-- Run from the rust/ directory:
--   rust\target\debug\lua.exe tests\debugload.lua

local function check(cond, msg)
  if not cond then
    error("FAIL: " .. tostring(msg), 2)
  end
end

local passed = 0
local function ok(name)
  passed = passed + 1
  print("[ok] " .. name)
end

-- ------------------------------ debug.traceback ------------------------------
local tb = debug.traceback("trace msg", 1)
check(type(tb) == "string", "traceback must return a string")
check(tb:find("trace msg", 1, true) ~= nil, "traceback message missing: " .. tostring(tb))
check(tb:find("stack traceback:", 1, true) ~= nil, "traceback header missing")
ok("debug.traceback")
print(tb)

local empty = debug.traceback()
check(type(empty) == "string" and empty:find("stack traceback:", 1, true), "traceback without message")
ok("debug.traceback()")

-- ------------------------------ debug.getinfo ------------------------------
local info = debug.getinfo(1, "Slun")
check(type(info) == "table", "getinfo must return a table")
check(info.what == "main", "getinfo what = " .. tostring(info.what))
check(type(info.currentline) == "number" and info.currentline > 0, "getinfo currentline")
check(type(info.short_src) == "string" and info.short_src:find("debugload", 1, true),
  "getinfo short_src = " .. tostring(info.short_src))
check(type(info.source) == "string" and info.source:sub(1, 1) == "@", "getinfo source")
check(info.linedefined == 0 and info.lastlinedefined == 0, "main chunk line range")
check(type(info.namewhat) == "string", "getinfo namewhat")
check(type(info.nups) == "number", "getinfo nups")
ok("debug.getinfo(level, \"Slun\")")

-- out of range level returns nil
check(debug.getinfo(1000, "S") == nil, "getinfo out of range must be nil")

local function plain() return 1 end
local fi = debug.getinfo(plain, "Sfl")
check(fi.what == "Lua", "getinfo(function) what = " .. tostring(fi.what))
check(fi.linedefined > 0 and fi.lastlinedefined >= fi.linedefined, "getinfo function line range")
check(fi.func == plain, "getinfo func field")
check(type(fi.currentline) == "number", "getinfo function currentline")
ok("debug.getinfo(function, \"Sfl\")")

-- C function info
local ci = debug.getinfo(print, "S")
check(ci.what == "C" and ci.linedefined == -1, "getinfo of a C function")
ok("debug.getinfo(C function)")

-- activelines
local li = debug.getinfo(plain, "L")
check(type(li.activelines) == "table", "getinfo activelines")
local lcount = 0
for _ in pairs(li.activelines) do lcount = lcount + 1 end
check(lcount > 0, "activelines must not be empty")
ok("debug.getinfo(function, \"L\")")

-- name resolution
local function named()
  return debug.getinfo(1, "n")
end
local ni = named()
check(type(ni.name) == "string" and ni.name == "named", "getinfo name = " .. tostring(ni.name))
check(ni.namewhat == "local", "getinfo namewhat = " .. tostring(ni.namewhat))
ok("debug.getinfo name resolution")

-- ------------------------------ getlocal / setlocal ------------------------------
local function inner(a, b)
  local c = a + b
  local n1, v1 = debug.getlocal(1, 1)
  check(n1 == "a" and v1 == a, "getlocal #1 = " .. tostring(n1) .. " " .. tostring(v1))
  local n2, v2 = debug.getlocal(1, 2)
  check(n2 == "b" and v2 == b, "getlocal #2 = " .. tostring(n2) .. " " .. tostring(v2))
  local n3, v3 = debug.getlocal(1, 3)
  check(n3 == "c" and v3 == c, "getlocal #3 = " .. tostring(n3) .. " " .. tostring(v3))
  local sn = debug.setlocal(1, 3, 100)
  check(sn == "c", "setlocal returns the local name, got " .. tostring(sn))
  check(c == 100, "setlocal changed c to " .. tostring(c))
  local n4 = debug.getlocal(1, 40)
  check(n4 == nil, "getlocal out of range must be nil")
  return c
end

local function outer()
  return inner(3, 4)
end
check(outer() == 100, "nested getlocal/setlocal")
ok("debug.getlocal / debug.setlocal")

-- ------------------------------ getupvalue / setupvalue ------------------------------
local up = 10
local function withup() return up end
local un, uv = debug.getupvalue(withup, 1)
check(un == "up" and uv == 10, "getupvalue = " .. tostring(un) .. " " .. tostring(uv))
local usn = debug.setupvalue(withup, 1, 20)
check(usn == "up", "setupvalue returns the upvalue name")
check(withup() == 20, "setupvalue changed the upvalue")
check(debug.getupvalue(withup, 5) == nil, "getupvalue out of range must be nil")
ok("debug.getupvalue / debug.setupvalue")

-- ------------------------------ registry / metatables ------------------------------
check(type(debug.getregistry()) == "table", "getregistry must return a table")
local t = {}
check(debug.getmetatable(t) == nil, "a fresh table has no metatable")
local mt = { __index = function() return 42 end }
debug.setmetatable(t, mt)
check(debug.getmetatable(t) == mt, "getmetatable after debug.setmetatable")
check(t.unknown == 42, "debug.setmetatable installed a working metatable")
debug.setmetatable(t, nil)
check(debug.getmetatable(t) == nil, "debug.setmetatable(t, nil) removed the metatable")
ok("debug.getregistry / getmetatable / setmetatable")

-- ------------------------------ fenv ------------------------------
local envf = function() return 1 end
check(debug.getfenv(envf) == _G, "getfenv of a Lua function is _G")
local env2 = { z = 9 }
local envf2 = debug.setfenv(envf, env2)
check(type(envf2) == "function", "setfenv returns the function")
check(debug.getfenv(envf2) == env2, "setfenv changed the environment")
check(envf2() == 1, "the re-environmented function still runs")
check(pcall(debug.setfenv, {}, {}) == false, "setfenv must reject non functions")
-- the environment lives in the (shared) closure: changing it through one
-- reference must affect the other references
local envf3 = function() return XG end
debug.setfenv(envf3, { XG = 7 })
check(envf3() == 7, "setfenv must change the callable function: " .. tostring(envf3()))
check(debug.getfenv(envf3).XG == 7, "getfenv sees the new environment")
ok("debug.getfenv / debug.setfenv")

-- ------------------------------ sethook / gethook ------------------------------
local hookcount = 0
local hookfn = function(ev, line)
  hookcount = hookcount + 1
end
debug.sethook(hookfn, "l")
local x = 0
for i = 1, 20 do x = x + i end
debug.sethook()
check(hookcount > 0, "line hook fired (" .. tostring(hookcount) .. " times)")
local hf, hm = debug.gethook()
check(hf == nil and hm == "", "gethook after sethook()")
debug.sethook(hookfn, "c")
local hf2, hm2 = debug.gethook()
check(hf2 == hookfn, "gethook returns the hook function")
check(hm2 == "c", "gethook mask = " .. tostring(hm2))
debug.sethook()
local hf3, hm3, hc3 = debug.gethook()
check(hf3 == nil and hm3 == "" and hc3 == 0, "gethook after off")
ok("debug.sethook / debug.gethook")

-- ------------------------------ coroutines ------------------------------
local co = coroutine.create(function(p)
  local q = p * 2
  coroutine.yield()
  return q
end)
coroutine.resume(co, 21)
-- level 0 of a suspended coroutine is the C function `yield', level 1 the body
local co_info0 = debug.getinfo(co, 0, "S")
check(type(co_info0) == "table" and co_info0.what == "C", "getinfo(co, 0) must be the C yield")
local co_info = debug.getinfo(co, 1, "S")
check(type(co_info) == "table" and co_info.what == "Lua", "getinfo on a coroutine")
local cn, cv = debug.getlocal(co, 1, 2)
check(cn == "q" and cv == 42, "getlocal on a coroutine = " .. tostring(cn) .. " " .. tostring(cv))
local cotb = debug.traceback(co)
check(type(cotb) == "string" and cotb:find("stack traceback:", 1, true), "traceback on a coroutine")
ok("debug.getinfo/getlocal/traceback on a coroutine")

-- ------------------------------ package table ------------------------------
check(type(package) == "table", "no global `package' table")
check(type(package.path) == "string", "package.path")
check(type(package.cpath) == "string", "package.cpath")
check(type(package.loaded) == "table", "package.loaded")
check(debug.getregistry()._LOADED == package.loaded, "package.loaded is registry._LOADED")
check(type(package.preload) == "table", "package.preload")
check(type(package.config) == "string", "package.config")
check(package.config:find("\n", 1, true) ~= nil, "package.config must be multiline")
check(type(package.loadlib) == "function", "package.loadlib")
check(type(package.seeall) == "function", "package.seeall")
check(type(package.loaders) == "table", "package.loaders")
check(type(require) == "function", "global require")
check(package.path:find("?.lua", 1, true) ~= nil, "package.path default templates: " .. package.path)
check(package.loaded._G ~= nil, "package.loaded._G")
check(package.loaded.package == package, "package.loaded.package == package")
ok("package table")

-- loadlib is a stub: nil + message + where
local lib, lerr, lwhere = package.loadlib("nosuch.dll", "luaopen_nosuch")
check(lib == nil, "package.loadlib must return nil")
check(type(lerr) == "string" and lerr:find("dynamic libraries not enabled", 1, true),
  "loadlib error message: " .. tostring(lerr))
check(lwhere == "open", "loadlib where = " .. tostring(lwhere))
ok("package.loadlib stub")

-- ------------------------------ require ------------------------------
package.path = "tests\\?.lua;" .. package.path
local m = require("mymod")
check(type(m) == "table", "require must return the module table")
check(m.greeting == "hello", "module field")
check(m.add(2, 3) == 5, "module function")
check(package.loaded.mymod == m, "require sets package.loaded[name]")
local m2 = require("mymod")
check(m2 == m, "require caches the module")
ok("require of a Lua file")

-- preload searcher
package.preload.preloaded = function(name)
  return { name = name }
end
local pm = require("preloaded")
check(type(pm) == "table" and pm.name == "preloaded", "require through package.preload")
check(package.loaded.preloaded == pm, "preload module in package.loaded")
ok("require through package.preload")

-- a module that uses module()
local old = require("oldmod")
check(type(old) == "table", "require of a module() module")
check(old._NAME == "oldmod", "module() sets _NAME: " .. tostring(old._NAME))
check(old._M == old, "module() sets _M")
local old2 = require("oldmod2")
check(old2._NAME == "oldmod2", "module() _NAME: " .. tostring(old2._NAME))
check(old2._PACKAGE == "", "module() _PACKAGE")
check(old2.value == 42, "module() environment (value = " .. tostring(old2.value) .. ")")
check(type(old2.f) == "function" and old2.f() == "hello from module", "module() function")
check(_G.value == nil, "module() must not leak into _G")
ok("require of a module() module")

-- missing module: require raises an error that lists what was tried
local rok, rerr = pcall(require, "definitely_missing_module")
check(not rok, "require of a missing module must fail")
rerr = tostring(rerr)
check(rerr:find("not found", 1, true) ~= nil, "missing module error: " .. rerr)
check(rerr:find("no field package.preload", 1, true) ~= nil, "error mentions preload searcher")
check(rerr:find("no file", 1, true) ~= nil, "error mentions the files tried")
ok("require of a missing module")

-- loop / previous error detection
package.preload.loopmod = function() return true end
check(require("loopmod") == true, "require returns true for a nil-returning module")
check(package.loaded.loopmod == true, "package.loaded[name] = true")
ok("require default result")

-- ------------------------------ traceback details ------------------------------
check(package.config == "\\\n;\n?\n!\n-", "package.config content")
local notstr = {}
check(debug.traceback(notstr, 1) == notstr, "traceback with a non-string message returns it")

local function rec(n)
  if n == 0 then
    return debug.traceback("deep", 1)
  end
  local r = rec(n - 1)
  return r
end
local deep = rec(30)
check(type(deep) == "string", "deep traceback")
check(deep:find("stack traceback:", 1, true) ~= nil, "deep traceback header")
check(deep:find("\n\t...", 1, true) ~= nil, "deep traceback must be truncated")
ok("debug.traceback truncation and non-string messages")

-- ------------------------------ count hooks ------------------------------
local counter = 0
debug.sethook(function() counter = counter + 1 end, "", 50)
local acc = 0
for i = 1, 200 do acc = acc + i end
debug.sethook()
check(counter > 0, "count hook fired (" .. tostring(counter) .. ")")
ok("debug.sethook count hook")

-- ------------------------------ misc argument checks ------------------------------
check(select("#", debug.getupvalue(print, 1)) == 0, "getupvalue on a C function returns nothing")
check(pcall(debug.setmetatable, {}) == false, "setmetatable without metatable argument")
check(pcall(debug.getinfo, {}) == false, "getinfo with a bad argument")
ok("argument checking")

-- ------------------------------ require search details ------------------------------
-- a module name with a dot is translated to a directory separator
local dm = require("sub.deepmod")
check(type(dm) == "table" and dm.tag == "deep", "require of a dotted module name: " .. tostring(dm.tag))

-- the preload searcher runs before the file searcher
package.preload.bothmod = function()
  return { source = "preload" }
end
local bm = require("bothmod")
check(bm.source == "preload", "preload must win over the file searcher")

-- package.loaded short-circuits the searchers
package.loaded.fakemod = "cached"
check(require("fakemod") == "cached", "require honours package.loaded")

-- templates are tried in order; `?' is replaced by the module name
local savedpath = package.path
package.path = "nope\\?.lua;tests\\?.lua"
local sm = require("secondmod")
check(type(sm) == "table" and sm.tag == "second", "require tried the second template")
local mok, merr = pcall(require, "missing_in_both")
check(not mok, "missing module must fail")
merr = tostring(merr)
check(merr:find("no file 'nope", 1, true) ~= nil, "error lists first template: " .. merr)
check(merr:find("no file 'tests", 1, true) ~= nil, "error lists second template")
package.path = savedpath

-- a module requiring itself is detected
local sok, serr = pcall(require, "selfmod")
check(not sok, "self-require must fail")
check(tostring(serr):find("loop or previous error loading module", 1, true) ~= nil,
  "loop detection message: " .. tostring(serr))
ok("require search order / loop detection")

-- ------------------------------ custom searcher ------------------------------
local custom_loader = function(name)
  if name == "custommod" then
    return function(n)
      return { tag = n }
    end
  end
  return "\n\tno custom module '" .. name .. "'"
end
package.loaders[#package.loaders + 1] = custom_loader
local cm = require("custommod")
check(type(cm) == "table" and cm.tag == "custommod", "custom searcher used by require")
check(package.loaded.custommod == cm, "custom searcher sets package.loaded")
ok("custom package.loaders searcher")

-- ------------------------------ hook masks ------------------------------
debug.sethook(hookfn, "crl")
local _, hml = debug.gethook()
check(hml == "crl", "hook mask round trip: " .. tostring(hml))
debug.sethook()

-- traceback with an explicit level
local t2 = debug.traceback("lvl", 2)
check(type(t2) == "string" and t2:find("stack traceback:", 1, true) ~= nil, "traceback level 2")
ok("hook mask round trip / traceback level")

-- ------------------------------ load errors ------------------------------
local bok, berr = pcall(require, "badsyntax")
check(not bok, "loading a module with a syntax error must fail")
check(tostring(berr):find("error loading module", 1, true) ~= nil,
  "loaderror message: " .. tostring(berr))

local spath = package.path
package.path = nil
local pok, perr = pcall(require, "anything_missing")
check(not pok, "require with package.path = nil must fail")
check(tostring(perr):find("must be a string", 1, true) ~= nil,
  "package.path type check: " .. tostring(perr))
package.path = spath
ok("load error and package.path type check")

print(("ALL DEBUG/LOAD TESTS PASSED (%d checks)"):format(passed))
