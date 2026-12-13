-- tests for the math and table libraries
local function eq(a, b, msg)
  if a ~= b then error((msg or '') .. ' expected ' .. tostring(b) .. ' got ' .. tostring(a), 2) end
end
local function approx(a, b, eps, msg)
  eps = eps or 1e-12
  if math.abs(a - b) > eps then
    error((msg or '') .. ' expected ' .. tostring(b) .. ' got ' .. tostring(a), 2)
  end
end

-- ---------------------------------------------------------------- math basics
eq(math.abs(-3), 3, 'abs -3')
eq(math.abs(3), 3, 'abs 3')
eq(math.abs(-3.5), 3.5, 'abs -3.5')
eq(math.ceil(3.2), 4, 'ceil')
eq(math.ceil(-3.2), -3, 'ceil neg')
eq(math.floor(3.8), 3, 'floor')
eq(math.floor(-3.2), -4, 'floor neg')
eq(math.sqrt(16), 4, 'sqrt')
approx(math.sqrt(2) * math.sqrt(2), 2, 1e-12, 'sqrt2')
eq(math.pow(2, 10), 1024, 'pow')
eq(math.pow(2, 0.5), math.sqrt(2), 'pow .5')
eq(math.exp(0), 1, 'exp')
eq(math.exp(1), 2.718281828459045, 'exp1')
eq(math.log(1), 0, 'log1')
eq(math.log(math.exp(2)), 2, 'log e2')
eq(math.log10(100), 2, 'log10')
eq(math.log10(1000), 3, 'log10 1000')
approx(math.deg(math.pi), 180, 1e-9, 'deg')
approx(math.rad(180), math.pi, 1e-12, 'rad')
approx(math.deg(math.rad(37)), 37, 1e-9, 'deg/rad roundtrip')

-- trigonometry
eq(math.sin(0), 0, 'sin0')
eq(math.cos(0), 1, 'cos0')
eq(math.tan(0), 0, 'tan0')
approx(math.sin(math.pi / 2), 1, 1e-12, 'sin pi/2')
approx(math.cos(math.pi), -1, 1e-12, 'cos pi')
approx(math.asin(1), math.pi / 2, 1e-12, 'asin1')
eq(math.acos(1), 0, 'acos1')
approx(math.atan(1), math.pi / 4, 1e-12, 'atan1')
approx(math.atan2(1, 0), math.pi / 2, 1e-12, 'atan2 1,0')
approx(math.atan2(0, -1), math.pi, 1e-12, 'atan2 0,-1')
eq(math.sinh(0), 0, 'sinh0')
eq(math.cosh(0), 1, 'cosh0')
eq(math.tanh(0), 0, 'tanh0')
approx(math.sinh(1), (math.exp(1) - math.exp(-1)) / 2, 1e-12, 'sinh1')
approx(math.cosh(1), (math.exp(1) + math.exp(-1)) / 2, 1e-12, 'cosh1')
approx(math.tanh(1), math.sinh(1) / math.cosh(1), 1e-12, 'tanh1')

-- fmod / modf
eq(math.fmod(7, 3), 1, 'fmod 7,3')
eq(math.fmod(-7, 3), -1, 'fmod -7,3')
eq(math.fmod(7, -3), 1, 'fmod 7,-3')
eq(math.fmod(5.5, 2), 1.5, 'fmod 5.5,2')
eq(math.fmod(-5.5, 2), -1.5, 'fmod -5.5,2')
eq(math.mod(7, 3), 1, 'mod alias')
local ip, fp = math.modf(3.7)
eq(ip, 3, 'modf ip')
approx(fp, 0.7, 1e-12, 'modf fp')
local nip, nfp = math.modf(-3.7)
eq(nip, -3, 'modf neg ip')
approx(nfp, -0.7, 1e-12, 'modf neg fp')
local zip, zfp = math.modf(0)
eq(zip, 0, 'modf zero ip')
eq(zfp, 0, 'modf zero fp')

-- frexp / ldexp
local m, e = math.frexp(8)
eq(m, 0.5, 'frexp 8 mantissa')
eq(e, 4, 'frexp 8 exp')
m, e = math.frexp(1)
eq(m, 0.5, 'frexp 1 mantissa')
eq(e, 1, 'frexp 1 exp')
m, e = math.frexp(3)
eq(m, 0.75, 'frexp 3 mantissa')
eq(e, 2, 'frexp 3 exp')
m, e = math.frexp(-3)
eq(m, -0.75, 'frexp -3 mantissa')
eq(e, 2, 'frexp -3 exp')
m, e = math.frexp(0.5)
eq(m, 0.5, 'frexp 0.5 mantissa')
eq(e, 0, 'frexp 0.5 exp')
m, e = math.frexp(0)
eq(m, 0, 'frexp 0 mantissa')
eq(e, 0, 'frexp 0 exp')
eq(math.ldexp(0.5, 4), 8, 'ldexp')
eq(math.ldexp(3, -2), 0.75, 'ldexp neg')
eq(math.ldexp(1, 10), 1024, 'ldexp 10')
eq(math.ldexp(0, 5), 0, 'ldexp zero')
approx(math.ldexp(1, -1074), 4.9406564584124654e-324, 1e-323, 'ldexp min subnormal')

-- max / min
eq(math.max(3), 3, 'max 1')
eq(math.max(3, 7, 2), 7, 'max 3')
eq(math.max(-1, -5, -3), -1, 'max neg')
eq(math.min(3), 3, 'min 1')
eq(math.min(3, 7, 2), 2, 'min 3')
eq(math.min(-1, -5, -3), -5, 'min neg')
eq(math.max(1.5, 1.25), 1.5, 'max float')
eq(math.min(1.5, 1.25), 1.25, 'min float')

-- constants
approx(math.pi, 3.141592653589793, 1e-15, 'pi')
eq(math.huge, math.huge, 'huge reflexive')
eq(math.huge > 1e300, true, 'huge big')

-- errors
eq(pcall(math.abs, 'x'), false, 'abs bad arg')
eq(pcall(math.abs), false, 'abs no arg')
eq(pcall(math.max), false, 'max no args')
eq(pcall(math.sqrt, {}), false, 'sqrt table')
eq(pcall(math.random, 1, 2, 3), false, 'random 3 args')
eq(pcall(math.random, 0), false, 'random empty interval')
eq(pcall(math.random, 5, 3), false, 'random inverted interval')
eq(pcall(math.ldexp, 1, {}), false, 'ldexp bad exp')

-- ---------------------------------------------------------------- random
math.randomseed(12345)
local r1, r2, r3 = math.random(), math.random(), math.random()
-- first values of `java.util.Random(12345).nextDouble()`
approx(r1, 0.36180310716047, 1e-14, 'random java value 1')
approx(r2, 0.93299348528854, 1e-14, 'random java value 2')
approx(r3, 0.83309134897102, 1e-14, 'random java value 3')
math.randomseed(12345)
eq(math.random(), r1, 'randomseed repeat 1')
eq(math.random(), r2, 'randomseed repeat 2')
eq(math.random(), r3, 'randomseed repeat 3')
math.randomseed(12345)
for i = 1, 200 do
  local r = math.random()
  eq(r >= 0 and r < 1, true, 'random unit range')
  eq(r, r, 'random not nan')
end
math.randomseed(999)
local seen = {}
for i = 1, 500 do
  local u = math.random(5)
  eq(u, math.floor(u), 'random int')
  eq(u >= 1 and u <= 5, true, 'random 5 range')
  seen[u] = true
end
for i = 1, 5 do eq(seen[i], true, 'random 5 covers ' .. i) end
for i = 1, 500 do
  local v = math.random(-3, 3)
  eq(v, math.floor(v), 'random l,u int')
  eq(v >= -3 and v <= 3, true, 'random l,u range')
end
eq(math.random(1), 1, 'random 1')
eq(math.random(1, 1), 1, 'random 1,1')
eq(pcall(math.randomseed), false, 'randomseed no arg')

print('math tests passed')

-- ---------------------------------------------------------------- table.concat
local t = {'a', 'b', 'c'}
eq(table.concat(t), 'abc', 'concat default')
eq(table.concat(t, '-'), 'a-b-c', 'concat sep')
eq(table.concat(t, ',', 2, 3), 'b,c', 'concat range')
eq(table.concat(t, ',', 2), 'b,c', 'concat from')
eq(table.concat(t, ',', 1, 2), 'a,b', 'concat first two')
eq(table.concat({}), '', 'concat empty')
eq(table.concat({}, '-'), '', 'concat empty sep')
eq(table.concat({1, 2, 3}), '123', 'concat numbers')
eq(table.concat({1, 2, 3}, '+'), '1+2+3', 'concat numbers sep')
local okc, errc = pcall(table.concat, {1, {}, 3})
eq(okc, false, 'concat invalid value')
eq(pcall(table.concat, nil), false, 'concat nil table')

-- ---------------------------------------------------------------- table.insert
local a = {1, 2, 3}
table.insert(a, 4)
eq(#a, 4, 'insert len')
eq(a[4], 4, 'insert end')
table.insert(a, 1, 0)
eq(a[1], 0, 'insert front')
eq(a[2], 1, 'insert front shifted')
eq(a[5], 4, 'insert front tail')
table.insert(a, 3, 99)
eq(a[3], 99, 'insert middle value')
eq(a[4], 2, 'insert middle shifted')
table.insert(a, 9, 'x')
eq(a[9], 'x', 'insert grows')
eq(pcall(table.insert, {}), false, 'insert no value')
eq(pcall(table.insert, {}, 1, 2, 3), false, 'insert too many args')
eq(pcall(table.insert, nil, 1), false, 'insert nil table')

local e1 = {}
table.insert(e1, 'only')
eq(e1[1], 'only', 'insert empty')

-- ---------------------------------------------------------------- table.remove
local r = {1, 2, 3}
eq(table.remove(r), 3, 'remove last')
eq(#r, 2, 'remove last len')
eq(table.remove(r, 1), 1, 'remove first')
eq(r[1], 2, 'remove first shifted')
eq(table.remove({}), nil, 'remove empty')
eq(table.remove({}, 1), nil, 'remove empty pos')
local r2 = {1, 2, 3}
eq(table.remove(r2, 2), 2, 'remove middle')
eq(r2[1], 1, 'remove middle first')
eq(r2[2], 3, 'remove middle shifted')
eq(r2[3], nil, 'remove middle cleared')
eq(table.remove(r2, 10), nil, 'remove out of bounds')
eq(table.remove(r2, 0), nil, 'remove zero pos')

-- ---------------------------------------------------------------- table.maxn
eq(table.maxn({1, 2, 3}), 3, 'maxn seq')
eq(table.maxn({}), 0, 'maxn empty')
eq(table.maxn({1, 2, nil, 4}), 4, 'maxn hole')
eq(table.maxn({[10] = 'x', a = 1}), 10, 'maxn sparse')
eq(table.maxn({a = 100, b = 2}), 0, 'maxn no numeric')
eq(table.maxn({[-5] = 1, [2] = 1}), 2, 'maxn negatives')
eq(pcall(table.maxn, nil), false, 'maxn nil')

-- ---------------------------------------------------------------- table.getn/foreach
eq(table.getn({1, 2, 3, 4}), 4, 'getn')
eq(table.getn({}), 0, 'getn empty')
eq(table.setn and pcall(table.setn, {}, 3), false, 'setn obsolete')
eq(table.foreachi({10, 20, 30}, function(i, v) if v == 20 then return i end end), 2, 'foreachi')
eq(table.foreachi({10, 20, 30}, function(i, v) end), nil, 'foreachi nil')
eq(table.foreach({a = 1, b = 2}, function(k, v) if k == 'b' then return v end end), 2, 'foreach')
eq(table.foreach({a = 1}, function(k, v) end), nil, 'foreach nil')

-- ---------------------------------------------------------------- table.sort
local s = {3, 1, 2}
table.sort(s)
eq(s[1], 1, 'sort 1')
eq(s[2], 2, 'sort 2')
eq(s[3], 3, 'sort 3')

local desc = {3, 1, 2}
table.sort(desc, function(x, y) return x > y end)
eq(desc[1], 3, 'sort desc 1')
eq(desc[2], 2, 'sort desc 2')
eq(desc[3], 1, 'sort desc 3')

local strs = {'pear', 'apple', 'fig', 'banana'}
table.sort(strs)
eq(strs[1], 'apple', 'sort strings 1')
eq(strs[2], 'banana', 'sort strings 2')
eq(strs[3], 'fig', 'sort strings 3')
eq(strs[4], 'pear', 'sort strings 4')

local singles = {}
table.sort(singles)
eq(#singles, 0, 'sort empty')
local one = {5}
table.sort(one)
eq(one[1], 5, 'sort single')
local two = {2, 1}
table.sort(two)
eq(two[1], 1, 'sort two 1')
eq(two[2], 2, 'sort two 2')
local dup = {2, 1, 2, 1, 2}
table.sort(dup)
eq(dup[1], 1, 'sort dup 1')
eq(dup[2], 1, 'sort dup 2')
eq(dup[3], 2, 'sort dup 3')
eq(dup[4], 2, 'sort dup 4')
eq(dup[5], 2, 'sort dup 5')

-- larger pseudorandom array (deterministic LCG defined in Lua)
local big = {}
local seed = 1234567
for i = 1, 150 do
  seed = (seed * 1103515245 + 12345) % 2147483648
  big[i] = seed % 1000 - 500
end
table.sort(big)
for i = 2, #big do eq(big[i - 1] <= big[i], true, 'sort big order ' .. i) end
eq(#big, 150, 'sort big len')

-- sort with comparator that errors: the error must propagate
local ok, err = pcall(function()
  table.sort({3, 1, 2}, function(x, y) error('boom') end)
end)
eq(ok, false, 'sort comparator error')
eq(type(err), 'string', 'sort comparator error type')
print('sort comparator error:', err)

-- invalid order function (always true comparator) must be detected
local ok2 = pcall(table.sort, {1, 2, 3, 4, 5, 6, 7, 8}, function(x, y) return true end)
eq(ok2, false, 'sort invalid order function')

-- comparator that is not a function
eq(pcall(table.sort, {1, 2}, 5), false, 'sort bad comparator')
eq(pcall(table.sort, nil), false, 'sort nil table')

-- original array must not gain extra stack values around sort
local orig = {5, 4, 3, 2, 1}
table.sort(orig, function(x, y) return x < y end)
eq(#orig, 5, 'sort keeps len')
eq(orig[1], 1, 'sort keeps 1')
eq(orig[5], 5, 'sort keeps 5')

-- ---------------------------------------------------------------- extra edges
-- frexp/ldexp roundtrip and normalized mantissa range
local widths = {1, -1, 0.5, -0.5, 3.25, -3.25, 1e-300, 1e300, 12345.678, 7}
for _, x in ipairs(widths) do
  local fm, fe = math.frexp(x)
  approx(math.ldexp(fm, fe), x, math.abs(x) * 1e-15, 'frexp/ldexp roundtrip')
  eq(math.abs(fm) >= 0.5 and math.abs(fm) < 1, true, 'frexp mantissa range')
end

-- random over the full i32 interval must not overflow
math.randomseed(42)
for i = 1, 50 do
  local z = math.random(-2147483648, 2147483647)
  eq(z, math.floor(z), 'random full int')
  eq(z >= -2147483648 and z <= 2147483647, true, 'random full range')
end

-- concat edges
eq(table.concat({1, 2, 3}, ',', 2, 1), '', 'concat empty interval')
eq(table.concat({1, 2, 3}, ',', 3, 3), '3', 'concat one element')
eq(pcall(table.concat, {1, 2}, ',', 1, 3), false, 'concat past end')

-- maxn with float keys
eq(table.maxn({[2.5] = 1, [4] = 2}), 4, 'maxn float keys')

-- insert beyond the end
local g = {1}
table.insert(g, 5, 'z')
eq(g[5], 'z', 'insert beyond end')
eq(g[1], 1, 'insert beyond end keeps')

-- compare table.sort against a reference insertion sort (ascending)
local function insertion_sort(t, comp)
  for i = 2, #t do
    local v = t[i]
    local j = i - 1
    while j >= 1 and not comp(t[j], v) do
      t[j + 1] = t[j]
      j = j - 1
    end
    t[j + 1] = v
  end
end
local ascending = function(x, y) return x < y end
local descending = function(x, y) return x > y end
local base = {}
seed = 987654321
for i = 1, 200 do
  seed = (seed * 1103515245 + 12345) % 2147483648
  base[i] = seed % 101 - 50
end
local expected = {}
for i = 1, #base do expected[i] = base[i] end
insertion_sort(expected, ascending)
table.sort(base)
for i = 1, #base do eq(base[i], expected[i], 'sort vs insertion asc ' .. i) end

for i = 1, #base do base[i] = expected[#base - i + 1] end -- descending values
local expected_desc = {}
for i = 1, #base do expected_desc[i] = base[i] end
insertion_sort(expected_desc, descending)
table.sort(base, descending)
for i = 1, #base do eq(base[i], expected_desc[i], 'sort vs insertion desc ' .. i) end

-- sort uses __lt metamethods when no comparator is given
local mt = {__lt = function(x, y) return x.v < y.v end}
local objs = {setmetatable({v = 3}, mt), setmetatable({v = 1}, mt), setmetatable({v = 2}, mt)}
table.sort(objs)
eq(objs[1].v, 1, 'sort __lt 1')
eq(objs[2].v, 2, 'sort __lt 2')
eq(objs[3].v, 3, 'sort __lt 3')

-- mixed incomparable values must raise an error
eq(pcall(table.sort, {1, 'x'}), false, 'sort mixed types')

print('table tests passed')
