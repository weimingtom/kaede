-- standard library tests
local function eq(a,b,msg) if a ~= b then error((msg or 'std')..': expected '..tostring(b)..' got '..tostring(a), 2) end end
local function check(cond,msg) if not cond then error(msg or 'check failed', 2) end end

-- ===== string =====
eq(string.len('hello'), 5)
eq(('hello'):len(), 5)
eq(string.sub('hello', 2, 4), 'ell')
eq(string.sub('hello', -3), 'llo')
eq(string.sub('hello', 2), 'ello')
eq(string.upper('aBc'), 'ABC')
eq(string.lower('aBc'), 'abc')
eq(string.rep('ab', 3), 'ababab')
-- (Lua 5.1 has no separator argument)
eq(string.reverse('abc'), 'cba')
eq(string.byte('A'), 65)
eq(string.byte('ABC', 1, 3), 65)
local b1,b2,b3 = string.byte('ABC', 1, 3)
eq(b1,65) eq(b2,66) eq(b3,67)
eq(string.char(65,66,67), 'ABC')

-- find / match / gmatch / gsub
local s, e = string.find('hello world', 'world')
eq(s, 7) eq(e, 11)
eq(string.find('hello', 'l'), 3)
eq(string.find('hello', 'xyz'), nil)
local a, c = string.find('key=value', '(%w+)=(%w+)')
eq(a, 1) eq(c, 9)
local k, v = string.match('key=value', '(%w+)=(%w+)')
eq(k, 'key') eq(v, 'value')
eq(string.match('abc123', '%d+'), '123')
eq(string.match('  trim  ', '^%s*(.-)%s*$'), 'trim')
eq(string.gsub('hello world', 'o', '0'), 'hell0 w0rld')
local gs, n = string.gsub('hello world', 'o', '0')
eq(gs, 'hell0 w0rld') eq(n, 2)
eq(string.gsub('abc', '%w', '%0%0'), 'aabbcc')
eq(string.gsub('hello', '(l+)', '[%1]'), 'he[ll]o')
local words = {}
for w in string.gmatch('one two three', '%a+') do words[#words+1] = w end
eq(#words, 3) eq(words[2], 'two')
eq(string.gmatch, string.gfind)
check(string.find('abc', 'b', 1, true) == 2)

-- format
eq(string.format('%d', 42), '42')
eq(string.format('%5d', 42), '   42')
eq(string.format('%-5d|', 42), '42   |')
eq(string.format('%05d', 42), '00042')
eq(string.format('%x', 255), 'ff')
eq(string.format('%X', 255), 'FF')
eq(string.format('%o', 8), '10')
eq(string.format('%c', 65), 'A')
eq(string.format('%s', 'hi'), 'hi')
eq(string.format('%q', 'a"b'), '"a\\"b"')
eq(string.format('%.2f', 3.14159), '3.14')
eq(string.format('%e', 1234.5), '1.234500e+03')
eq(string.format('%g', 0.0001), '0.0001')
eq(string.format('%s %s', 1, 2), '1 2')
eq(string.format('%10.3f', math.pi), '     3.142')

-- ===== math =====
eq(math.floor(3.7), 3)
eq(math.ceil(3.2), 4)
eq(math.abs(-5), 5)
eq(math.sqrt(16), 4)
eq(math.max(1,5,3), 5)
eq(math.min(1,5,3), 1)
eq(math.fmod(7,3), 1)
eq(math.pow(2,10), 1024)
eq(math.exp(0), 1)
eq(math.log(1), 0)
eq(math.deg(math.pi), 180)
eq(math.rad(180), math.pi)
check(math.pi > 3.14 and math.pi < 3.15)
check(math.huge > 1e308)
local ip, fp = math.modf(3.25)
eq(ip, 3) check(fp > 0.24 and fp < 0.26)
local m, ex = math.frexp(8)
eq(m, 0.5) eq(ex, 4)
eq(math.ldexp(0.5, 4), 8)
local r = math.random()
check(r >= 0 and r <= 1)
math.randomseed(42)
local r1 = math.random(10)
math.randomseed(42)
local r2 = math.random(10)
eq(r1, r2)
check(r1 >= 1 and r1 <= 10)

-- ===== table =====
local t = {}
table.insert(t, 'a')
table.insert(t, 'b')
table.insert(t, 1, 'z')
eq(table.concat(t, ','), 'z,a,b')
eq(table.remove(t), 'b')
eq(table.remove(t, 1), 'z')
eq(#t, 1)
local nums = {5,2,8,1,9}
table.sort(nums)
eq(table.concat(nums, ','), '1,2,5,8,9')
table.sort(nums, function(a,b) return a > b end)
eq(table.concat(nums, ','), '9,8,5,2,1')
local mixed = {a=1, b=2, [10]=3}
eq(table.maxn(mixed), 10)
local ok = pcall(function() table.sort({1,2,3}, function(a,b) error('cmp') end) end)
eq(ok, false)

-- ===== os =====
local now = os.time()
check(type(now) == 'number' and now > 1000000000)
local d = os.date('*t', now)
check(type(d) == 'table' and d.year >= 2020)
eq(os.date('%Y', 0), '1970')
eq(os.difftime(now+10, now), 10)
check(type(os.clock()) == 'number')
check(type(os.getenv('PATH')) == 'string')
local tmp = os.tmpname()
check(type(tmp) == 'string' and #tmp > 0)

-- ===== io =====
local fname = os.tmpname()
local f = assert(io.open(fname, 'w'))
f:write('line1\n')
f:write('line2\n')
f:write('123\n')
f:close()
local rf = assert(io.open(fname, 'r'))
eq(rf:read('*l'), 'line1')
eq(rf:read('*l'), 'line2')
eq(rf:read('*n'), 123)
rf:close()
local rf2 = assert(io.open(fname, 'r'))
eq(rf2:read('*a'), 'line1\nline2\n123\n')
local n = rf2:seek('set', 0)
eq(n, 0)
eq(rf2:read(5), 'line1')
rf2:close()
local count = 0
for line in io.lines(fname) do count = count + 1 end
eq(count, 3)
eq(io.type(io.stdout), 'file')
os.remove(fname)

-- ===== debug =====
local function inner() return debug.traceback('tb', 1) end
local ok2, tb = pcall(inner)
check(ok2 and type(tb) == 'string')
local info = debug.getinfo(1)
eq(info.what, 'main')
local info2 = debug.getinfo(print)
eq(info2.what, 'C')
local function outer()
  local x = 42
  local function inner2() return x end
  local name, val = debug.getupvalue(inner2, 1)
  eq(name, 'x') eq(val, 42)
  debug.setupvalue(inner2, 1, 99)
  eq(inner2(), 99)
  local n2, v2 = debug.getlocal(1, 1)
  eq(n2, 'x') eq(v2, 99)
  debug.setlocal(1, 1, 7)
  eq(x, 7)
end
outer()
check(type(debug.getregistry()) == 'table')

-- ===== package / require =====
local modname = 'kaede_test_mod'
local modfile = 'kaede_test_mod.lua'
local mf = assert(io.open(modfile, 'w'))
mf:write('local M = {value = 123}\nfunction M.double(x) return x*2 end\nreturn M\n')
mf:close()
local oldpath = package.path
package.path = './?.lua;' .. oldpath
local mod = require(modname)
eq(mod.value, 123)
eq(mod.double(5), 10)
eq(require(modname), mod)
eq(package.loaded[modname], mod)
package.path = oldpath
os.remove(modfile)

-- ===== dump / undump =====
local function dumpee(a, b) return a + b, 'ok' end
local dumped = string.dump(dumpee)
check(type(dumped) == 'string' and #dumped > 0)
local reloaded = assert(loadstring(dumped))
local r1, r2 = reloaded(2, 3)
eq(r1, 5) eq(r2, 'ok')

print('stdlib tests passed')
