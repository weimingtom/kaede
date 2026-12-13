-- os/io library test (Rust port of Kurumi Lua 5.1)
local function eq(a, b, msg)
  if a ~= b then
    error((msg or '') .. ' expected ' .. tostring(b) .. ' got ' .. tostring(a), 2)
  end
end
local function truthy(v, msg) if not v then error(msg or 'expected truthy', 2) end end

-- ** os.time / os.date ****************************************************
local t = os.time()
assert(type(t) == 'number' and t > 1000000000, 'os.time')
local d = os.date('*t', t)
assert(type(d) == 'table')
assert(d.year >= 2020)
eq(os.time(d), t, 'os.time/os.date round-trip')

local u = os.date('!*t', t)
assert(u.year >= 2020)
eq(os.date('%Y', t), tostring(d.year), 'os.date %Y')
eq(os.date('%m', t), string.format('%02d', d.month), 'os.date %m')
eq(os.date('%d', t), string.format('%02d', d.day), 'os.date %d')
eq(os.date('%H:%M:%S', t), string.format('%02d:%02d:%02d', d.hour, d.min, d.sec), 'os.date time')
eq(os.date('!%Y-%m-%d', t), string.format('%04d-%02d-%02d', u.year, u.month, u.day), 'os.date utc')
eq(os.date('%j', t), string.format('%03d', d.yday), 'os.date %j')
eq(os.date('%w', t), tostring(d.wday - 1), 'os.date %w')
eq(os.date('%%', t), '%', 'os.date %%')
eq(os.date('%p', t), d.hour < 12 and 'AM' or 'PM', 'os.date %p')
local pretty = os.date('%A %B %e %F %T', t)
assert(type(pretty) == 'string' and #pretty > 10)
assert(#os.date('%c', t) > 10)
assert(#os.date() > 10)
assert(#os.date('!%Z %z', t) > 0)

-- explicit timestamps (UTC checked against known dates)
eq(os.date('!%Y-%m-%d %H:%M:%S', 0), '1970-01-01 00:00:00', 'epoch')
eq(os.date('!%Y-%m-%d', 86400), '1970-01-02', 'epoch+1d')
eq(os.date('!%Y-%m-%d', 2000000000), '2033-05-18', 'epoch 2e9')
local y2k = os.date('!*t', 946684800)
eq(y2k.year, 2000) eq(y2k.month, 1) eq(y2k.day, 1)
eq(y2k.hour, 0) eq(y2k.min, 0) eq(y2k.sec, 0)
eq(y2k.wday, 7) -- 2000-01-01 was a Saturday -> 7 (Sunday=1)
-- os.time() interprets a table as local time, so this only round-trips the
-- local representation (checked above).
eq(os.time(os.date('*t', 946684800)), 946684800, 'os.time local table')

local clock = os.clock()
assert(type(clock) == 'number' and clock >= 0, 'os.clock')

eq(os.difftime(10, 4), 6)
eq(os.difftime(10), 10)

truthy(os.getenv('PATH'), 'os.getenv PATH')
eq(os.getenv('LUA_NO_SUCH_VARIABLE_XYZ'), nil, 'os.getenv missing')
eq(os.setlocale('C'), 'C')
eq(os.setlocale(), 'C')
eq(os.setlocale('C', 'all'), 'C')

-- tmpname / remove / rename
local name = os.tmpname()
assert(type(name) == 'string' and #name > 0)
local f0 = assert(io.open(name, 'w'))
f0:write('x')
f0:close()
local renamed = name .. '.ren'
os.remove(renamed)
assert(os.rename(name, renamed), 'os.rename')
eq(os.remove(name), nil, 'os.remove missing')
truthy(os.remove(renamed), 'os.remove')
eq(os.remove(renamed), nil)

-- ** io.write / io.read on a real file ************************************
local path = os.tmpname()
local f = assert(io.open(path, 'w'))
eq(io.type(f), 'file')
truthy(string.match(tostring(f), '^file %(') ~= nil, 'file tostring')
truthy(f:write('hello\n', 'world\n', 42, '\n'), 'file:write')
truthy(f:flush(), 'file:flush')
f:close()
eq(io.type(f), 'closed file')
local ok, err = pcall(function() return f:read('*l') end)
assert(not ok, 'read on closed file should fail')
assert(string.match(tostring(err), 'closed file') ~= nil)

local rf = assert(io.open(path, 'r'))
eq(rf:read('*l'), 'hello', '*l')
eq(rf:read('*L'), 'world\n', '*L')
eq(rf:read('*n'), 42, '*n')
eq(rf:read('*l'), '', 'empty line')
eq(rf:read('*l'), nil, 'eof line')
eq(rf:seek('set', 0), 0, 'seek set')
eq(rf:read('*a'), 'hello\nworld\n42\n', '*a')
eq(rf:seek('set', 0), 0)
eq(rf:read(5), 'hello', 'read count')
eq(rf:read(0), '', 'read 0')
eq(rf:seek('cur'), 5, 'seek cur')
eq(rf:seek('end', -3), 12, 'seek end')
eq(rf:read('*a'), '42\n')
rf:close()

-- number parsing leaves the terminator for the next read
local nf_path = os.tmpname()
local nf = assert(io.open(nf_path, 'w'))
nf:write('  3.5 rest\n-7\n')
nf:close()
local nf = assert(io.open(nf_path))
eq(nf:read('*n'), 3.5, '*n decimal')
eq(nf:read('*a'), ' rest\n-7\n', '*a after number')
nf:close()
local nf = assert(io.open(nf_path))
eq(nf:read('*n'), 3.5)
eq(nf:read('*l'), ' rest', '*l after number')
eq(nf:read('*n'), -7, '*n negative')
nf:close()

-- invalid format
local bad = assert(io.open(path))
assert(not pcall(function() return bad:read('*x') end))
bad:close()

-- ** lines ****************************************************************
local count = 0
for line in io.lines(path) do
  count = count + 1
  if count == 1 then eq(line, 'hello') end
end
eq(count, 3, 'io.lines count')

local lf = assert(io.open(path))
local got = {}
for line in lf:lines() do got[#got + 1] = line end
lf:close()
eq(#got, 3)
eq(got[1], 'hello') eq(got[2], 'world') eq(got[3], '42')

-- ** append / seek ********************************************************
local af = assert(io.open(path, 'a'))
af:write('tail\n')
af:close()
local rf2 = assert(io.open(path))
eq(rf2:seek('end', -5), #'hello\nworld\n42\ntail\n' - 5)
eq(rf2:read('*a'), 'tail\n', 'append')
rf2:close()

-- ** setvbuf / flush ******************************************************
local sf = assert(io.open(path))
truthy(sf:setvbuf('full', 1024))
truthy(sf:flush())
sf:close()

-- ** write buffering (file:setvbuf semantics) *****************************
do
  local bpath = os.tmpname()
  local bw = assert(io.open(bpath, 'w'))
  local br = assert(io.open(bpath, 'r'))
  truthy(bw:setvbuf('full', 2000))
  bw:write('x')
  eq(br:read('*a'), '', 'full buffer must not be visible')
  bw:close()
  eq(br:seek('set'), 0)
  eq(br:read('*a'), 'x', 'close flushes the full buffer')

  local bw2 = assert(io.open(bpath, 'w'))
  truthy(bw2:setvbuf('no'))
  bw2:write('y')
  eq(br:seek('set'), 0)
  eq(br:read('*a'), 'y', 'unbuffered write is visible immediately')
  bw2:close()

  local bw3 = assert(io.open(bpath, 'a'))
  truthy(bw3:setvbuf('line'))
  bw3:write('z')
  eq(br:seek('set', 1), 1)
  eq(br:read('*a'), '', 'line buffer waits for a newline')
  bw3:write('a\n')
  eq(br:seek('set', 1), 1)
  eq(br:read('*a'), 'za\n', 'newline flushes the line buffer')
  bw3:close()
  br:close()

  -- seek on the same handle flushes pending output
  local sw = assert(io.open(bpath, 'w'))
  sw:write('abc')
  eq(sw:seek(), 3, 'seek flushes pending output')
  sw:close()
  local sr = assert(io.open(bpath))
  eq(sr:read('*a'), 'abc')
  sr:close()
  os.remove(bpath)
end

-- ** io.input / io.output *************************************************
local inpath = os.tmpname()
local of = assert(io.open(inpath, 'w'))
of:write('first\nsecond\n')
of:close()

eq(io.type(io.input()), 'file')
io.input(inpath)
eq(io.read('*l'), 'first', 'io.read via io.input')
eq(io.read('*l'), 'second')
eq(io.read('*l'), nil)
io.input(io.stdin)
eq(io.type(io.input()), 'file')

local outpath = os.tmpname()
io.output(outpath)
truthy(io.write('abc', 123, '\n'), 'io.write')
truthy(io.flush())
local current_output = io.output()
current_output:close()
io.output(io.stdout)
eq(io.type(io.output()), 'file')
local check = assert(io.open(outpath))
eq(check:read('*a'), 'abc123\n')
check:close()

io.write('io.write to stdout ok\n')

-- ** io.tmpfile ***********************************************************
local tf = assert(io.tmpfile())
eq(io.type(tf), 'file')
truthy(tf:write('tmpdata'))
eq(tf:seek('set', 0), 0)
eq(tf:read('*a'), 'tmpdata')
tf:close()
eq(io.type(tf), 'closed file')

-- ** io.type on non-files *************************************************
eq(io.type(42), nil)
eq(io.type({}), nil)
eq(io.type('x'), nil)
assert(not pcall(io.type))

-- ** standard handles *****************************************************
eq(io.type(io.stdin), 'file')
eq(io.type(io.stdout), 'file')
eq(io.type(io.stderr), 'file')
local std_res, std_msg = io.stdin:close()
eq(std_res, nil, 'closing stdin returns nil')
assert(string.match(tostring(std_msg), 'cannot close standard file') ~= nil,
  'closing stdin must be refused')
eq(io.type(io.stdin), 'file')
eq(io.input(), io.stdin)

-- ** os.execute ***********************************************************
eq(os.execute('cd .'), 0)
eq(os.execute(), 1)

-- ** io.popen (unsupported: pcall probes must see a failure) **************
local popen_ok, popen_err = pcall(io.popen, 'dir')
assert(not popen_ok and string.match(tostring(popen_err), 'popen not supported') ~= nil,
  'io.popen should report unsupported')

-- free the temp files
os.remove(path)
os.remove(inpath)
os.remove(outpath)
os.remove(nf_path)

print('osio tests passed')
