-- core language test
local function eq(a,b,msg) if a ~= b then error((msg or '')..' expected '..tostring(b)..' got '..tostring(a)) end end

-- recursion
local function fib(n) if n < 2 then return n end return fib(n-1)+fib(n-2) end
eq(fib(15), 610, 'fib')

-- multiple returns/assignment
local function three() return 1,2,3 end
local a,b,c = three()
eq(a,1) eq(b,2) eq(c,3)
local d,e = three()
eq(d,1) eq(e,2)

-- varargs
local function va(...) local n = select('#',...) return n, ... end
local n,x,y,z = va(10,20,30)
eq(n,3) eq(x,10) eq(y,20) eq(z,30)

-- while/repeat/break
local i, s = 1, 0
while i <= 10 do s = s + i; i = i + 1 end
eq(s,55)
local j = 0
repeat j = j + 2 until j >= 10
eq(j,10)
local k = 0
for q = 1, 100 do if q > 5 then break end k = q end
eq(k,5)
for q = 10, 1, -2 do k = q end
eq(k,2)

-- numeric for with float step
local t = {}
for q = 1, 2, 0.5 do t[#t+1] = q end
eq(#t, 3)

-- tables / pairs / ipairs
local tb = {10,20,30, x='y'}
local sum = 0
for idx,v in ipairs(tb) do sum = sum + v end
eq(sum,60)
local keys = 0
for kk,vv in pairs(tb) do keys = keys + 1 end
eq(keys,4)

-- nested tables
local nt = {a={b={c=42}}}
eq(nt.a.b.c, 42)
nt.a.b.c = 43
eq(nt.a.b.c, 43)

-- string ops
eq('abc'..'def', 'abcdef')
eq(#'hello', 5)
eq(type(('abc')), 'string')
eq('a' < 'b', true)
eq('abc' == 'abc', true)
eq('abc' ~= 'abd', true)
eq(tostring(12), '12')
eq(tonumber('42'), 42)
eq(tonumber('0x10'), 16)
eq(tonumber('nope'), nil)
eq(tonumber('10', 2), 2)

-- comparison / equality
eq(1 == 1.0, true)
eq(1 < 2, true)
eq(nil == false, false)
eq(0 == false, false)

-- metatables
local mt = {
  __add = function(a,b) return 'add' end,
  __sub = function(a,b) return 'sub' end,
  __eq  = function(a,b) return true end,
  __lt  = function(a,b) return true end,
  __le  = function(a,b) return false end,
  __concat = function(a,b) return 'cat' end,
  __len = function(a) return 99 end,
  __call = function(self, v) return v*2 end,
  __newindex = function(t,k,v) rawset(t, k, v*10) end,
  __tostring = function(a) return 'OBJ' end,
}
local o1 = setmetatable({}, mt)
local o2 = setmetatable({}, mt)
eq(o1+o2, 'add')
eq(o1-o2, 'sub')
eq(o1==o2, true)
eq(o1<o2, true)
eq(o1<=o2, false)
eq(o1..o2, 'cat')
eq(#o1, 0) -- Lua 5.1 ignores __len for tables
eq(o1(21), 42)
o1.z = 5
eq(rawget(o1,'z'), 50)
eq(tostring(o1), 'OBJ')

-- __index chain
local base = {foo = 'bar'}
local derived = setmetatable({}, {__index = base})
eq(derived.foo, 'bar')

-- pcall
local ok, err = pcall(function() error('boom') end)
eq(ok, false)
local ok2, v2 = pcall(function() return 5 end)
eq(ok2, true) eq(v2, 5)
local ok3, e3 = pcall(function() local x = nil; return x.y end)
eq(ok3, false)

-- xpcall
local ok4, e4 = xpcall(function() error('x') end, function(e) return 'handled' end)
eq(ok4, false) eq(e4, 'handled')

-- error with table value
local ok5, e5 = pcall(function() error({code=1}) end)
eq(type(e5), 'table')
eq(e5.code, 1)

-- closures capture shared upvalue
local function mk()
  local n = 0
  local function inc() n = n + 1 return n end
  local function get() return n end
  return inc, get
end
local inc, get = mk()
inc(); inc()
eq(get(), 2)

-- method definitions
local Account = {}
Account.__index = Account
function Account.new(b) return setmetatable({balance=b}, Account) end
function Account:deposit(v) self.balance = self.balance + v return self.balance end
local acc = Account.new(100)
eq(acc:deposit(50), 150)

-- generic for with custom iterator
local function range(n)
  local i = 0
  return function() i = i + 1 if i <= n then return i end end
end
local total = 0
for v in range(4) do total = total + v end
eq(total, 10)

-- tail call deep
local function loop(n) if n == 0 then return 'done' end return loop(n-1) end
eq(loop(5000), 'done')

-- long strings and escapes
eq([[abc]], 'abc')
eq([==[a]b]==], 'a]b')
eq("a\tb", 'a\tb')
eq("\65\66", 'AB')
eq('\n', string and '\n' or '\n')

-- numeric formatting
eq(tostring(1), '1')
eq(tostring(1.5), '1.5')
eq(tostring(-0.5), '-0.5')
eq(tostring(1e10), '10000000000')
eq(tostring(2^53), '9.007199254741e+15')

-- coroutines
local co = coroutine.create(function(a, b)
  local c = coroutine.yield(a + b)
  return c * 2
end)
local okc, r1 = coroutine.resume(co, 3, 4)
eq(okc, true) eq(r1, 7)
local okc2, r2 = coroutine.resume(co, 10)
eq(okc2, true) eq(r2, 20)
eq(coroutine.status(co), 'dead')

local wrap = coroutine.wrap(function() coroutine.yield(1) coroutine.yield(2) return 3 end)
eq(wrap(), 1) eq(wrap(), 2) eq(wrap(), 3)

print('core tests passed')
