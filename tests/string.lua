-- Tests for the Lua 5.1 string library (port of LuaStrLib.java)
-- Run with: rust\target\debug\lua.exe rust\tests\string.lua

local failures = 0
local checks = 0

local function fail(msg)
  failures = failures + 1
  print("FAIL: " .. msg)
end

local function eq(got, expected, msg)
  checks = checks + 1
  if got ~= expected then
    fail((msg or "eq") .. " -- expected [" .. tostring(expected) ..
         "] got [" .. tostring(got) .. "]")
  end
end

local function pack(...)
  return {n = select('#', ...), ...}
end

local function eqret(msg, got, expected)
  checks = checks + 1
  if got.n ~= expected.n then
    fail(msg .. " -- expected " .. expected.n .. " values, got " .. got.n)
    return
  end
  for i = 1, expected.n do
    if got[i] ~= expected[i] then
      fail(msg .. " -- value #" .. i .. " expected [" .. tostring(expected[i]) ..
           "] got [" .. tostring(got[i]) .. "]")
      return
    end
  end
end

local function expect_error(msg, f, ...)
  checks = checks + 1
  local ok = pcall(f, ...)
  if ok then
    fail(msg .. " -- expected an error but call succeeded")
  end
end

local function expect_error_contains(msg, pat, f, ...)
  checks = checks + 1
  local ok, err = pcall(f, ...)
  if ok then
    fail(msg .. " -- expected an error but call succeeded")
    return
  end
  if type(err) ~= "string" or not string.find(err, pat, 1, true) then
    fail(msg .. " -- error [" .. tostring(err) .. "] does not contain [" .. pat .. "]")
  end
end

-- ---------------------------------------------------------------- len
eq(string.len(""), 0, "len empty")
eq(string.len("abc"), 3, "len abc")
eq(string.len("a\0b"), 3, "len embedded nul")
eq(string.len(123), 3, "len number coercion")
eq(#"abc", 3, "len operator")
expect_error("len table", string.len, {})

-- ---------------------------------------------------------------- sub
eq(string.sub("abc", 1, 2), "ab", "sub 1,2")
eq(string.sub("abc", 2), "bc", "sub 2")
eq(string.sub("abc", -2), "bc", "sub -2")
eq(string.sub("abc", -2, -1), "bc", "sub -2,-1")
eq(string.sub("abc", 1, -1), "abc", "sub 1,-1")
eq(string.sub("abc", 0), "abc", "sub 0")
eq(string.sub("abc", -100, 100), "abc", "sub far out of range")
eq(string.sub("abc", 5), "", "sub beyond end")
eq(string.sub("abc", 3, 1), "", "sub reversed")
eq(string.sub("", 1, -1), "", "sub empty")
eq(string.sub("abc", 2, 2), "b", "sub 2,2")
eq(string.sub("abc", -1, -2), "", "sub -1,-2")
eq(string.sub("abc", 1, 0), "", "sub 1,0")
eq(string.sub("a\0b", 1, -1), "a\0b", "sub nul bytes")

-- ---------------------------------------------------------------- byte/char
eqret("byte 1", pack(string.byte("A")), pack(65))
eqret("byte 2", pack(string.byte("ABC", 1, 3)), pack(65, 66, 67))
eqret("byte 3", pack(string.byte("ABC", -1)), pack(67))
eqret("byte 4", pack(string.byte("ABC", 2, -1)), pack(66, 67))
eqret("byte 5", pack(string.byte("ABC", 0)), pack()) -- Lua 5.1: empty range
eqret("byte 6", pack(string.byte("ABC", 4)), pack())
eqret("byte 7", pack(string.byte("ABC", 2, 1)), pack())
eqret("byte 8", pack(string.byte("\0\255", 1, 2)), pack(0, 255))
eqret("byte 9", pack(string.byte(string.char(0, 1, 2, 3, 254, 255), 1, 6)),
      pack(0, 1, 2, 3, 254, 255))
eq(string.char(), "", "char no args")
eq(string.char(65, 66, 67), "ABC", "char ABC")
eq(string.char(0), "\0", "char nul")
eq(string.char(255), "\255", "char 255")
eq(string.char(string.byte("\255")), "\255", "byte/char roundtrip")
expect_error("char 256", string.char, 256)
expect_error("char -1", string.char, -1)
-- full 0..255 roundtrip
local acc = ""
for i = 0, 255 do acc = acc .. string.char(i) end
eq(#acc, 256, "char all bytes length")
local okall = true
for i = 0, 255 do
  if string.byte(acc, i + 1) ~= i then okall = false end
end
eq(okall, true, "char/byte full roundtrip")

-- ---------------------------------------------------------------- case/reverse/rep
eq(string.lower("AbC1!"), "abc1!", "lower")
eq(string.upper("AbC1!"), "ABC1!", "upper")
eq(string.lower("a\0B"), "a\0b", "lower nul")
eq(string.reverse("abc"), "cba", "reverse")
eq(string.reverse(""), "", "reverse empty")
eq(string.reverse("a\0b"), "b\0a", "reverse nul")
eq(string.rep("ab", 3), "ababab", "rep 3")
eq(string.rep("ab", 0), "", "rep 0")
eq(string.rep("ab", -5), "", "rep negative")
eq(string.rep("", 100), "", "rep empty string")
eq(string.rep("x", 1), "x", "rep 1")
eq(#string.rep("ab", 1000), 2000, "rep long length")
eq(string.rep("ab", 1000):sub(1, 4), "abab", "rep long prefix")

-- ---------------------------------------------------------------- find (plain)
eqret("find 1", pack(string.find("abc", "b")), pack(2, 2))
eqret("find 2", pack(string.find("abc", "bc")), pack(2, 3))
eqret("find 3", pack(string.find("abc", "d")), pack(nil))
eqret("find 4", pack(string.find("abc", "", 1)), pack(1, 0))
eqret("find 5", pack(string.find("abc", "", 4)), pack(4, 3))
eqret("find 6", pack(string.find("abc", "", 5)), pack(4, 3))
eqret("find 7", pack(string.find("abc", "b", -2)), pack(2, 2))
eqret("find 8", pack(string.find("abc", "b", 10)), pack(nil))
eqret("find 9", pack(string.find("a.b", ".", 1, true)), pack(2, 2))
eqret("find 10", pack(string.find("a.b", ".")), pack(1, 1))
eqret("find 11", pack(string.find("abc", "c", 1, true)), pack(3, 3))
eqret("find 12", pack(string.find("abc", "b", 2)), pack(2, 2))
eqret("find 13", pack(string.find("abc", "b", 3)), pack(nil))
eqret("find 14", pack(string.find("abc", "a", -100)), pack(1, 1))
eqret("find 15", pack(string.find("a+b", "+")), pack(2, 2))
eqret("find 16", pack(string.find("a+b", "a+b")), pack(nil))
eqret("find 17", pack(string.find("abc", "bc", 1, false)), pack(2, 3))
eqret("find 18", pack(string.find("abc", "x", 1, true)), pack(nil))
eqret("find 19", pack(string.find("abc", "b", 2, true)), pack(2, 2))
eqret("find 20", pack(string.find("abcabc", "abc", 2)), pack(4, 6))

-- ---------------------------------------------------------------- find (patterns)
eqret("find cap 1", pack(string.find("abc", "(b)(c)")), pack(2, 3, "b", "c"))
eqret("find cap 2", pack(string.find("abc", "()b()")), pack(2, 2, 2, 3))
eqret("find anchor 1", pack(string.find("abc", "^abc")), pack(1, 3))
eqret("find anchor 2", pack(string.find("abc", "^bc")), pack(nil))
eqret("find anchor 3", pack(string.find("xabc", "^abc", 2)), pack(2, 4))
eqret("find anchordollar 1", pack(string.find("abc", "c$")), pack(3, 3))
eqret("find anchordollar 2", pack(string.find("abc", "$")), pack(4, 3))
eqret("find anchordollar 3", pack(string.find("abc", "a$")), pack(nil))
eqret("find anchordollar 4", pack(string.find("abc", "^$")), pack(nil))
eqret("find anchordollar 5", pack(string.find("", "^$")), pack(1, 0))
eqret("find caret literal", pack(string.find("a^b", "a^b")), pack(1, 3))
eqret("find ref capture", pack(string.find("abcabc", "(abc)%1")), pack(1, 6, "abc"))

-- ---------------------------------------------------------------- match
eqret("match 1", pack(string.match("hello 123", "(%a+) (%d+)")), pack("hello", "123"))
eqret("match 2", pack(string.match("abc", "()b()")), pack(2, 3))
eqret("match 3", pack(string.match("abc", "c$")), pack("c"))
eqret("match 4", pack(string.match("abc", "^a")), pack("a"))
eqret("match 5", pack(string.match("abc", "d")), pack(nil))
eqret("match 6", pack(string.match("  x", "^%s*")), pack("  "))
eqret("match 7", pack(string.match("abcabc", "(abc)%1")), pack("abc"))
eqret("match 8", pack(string.match("abcd", "(abc)%1")), pack(nil))
eqret("match 9", pack(string.match("key=value", "(%w+)=(%w+)")), pack("key", "value"))
eqret("match 10", pack(string.match("abc", ".")), pack("a"))
eqret("match 11", pack(string.match("abc", ".-")), pack(""))
eqret("match 12", pack(string.match("abc", ".*")), pack("abc"))
eqret("match 13", pack(string.match("abc", "%a*")), pack("abc"))
eqret("match 14", pack(string.match("", "%a*")), pack(""))
eqret("match 15", pack(string.match("aaa", "a?a")), pack("aa"))
eqret("match 16", pack(string.match("ab", "a?b")), pack("ab"))
eqret("match 17", pack(string.match("baaa", "a*")), pack(""))
eqret("match 18", pack(string.match("baaa", "a+")), pack("aaa"))
eqret("match 19", pack(string.match("aaab", "a-b")), pack("aaab"))
eqret("match 20", pack(string.match("aaa", "a-b")), pack(nil))
eqret("match 21", pack(string.match("abc", "x?b")), pack("b"))
eqret("match 22", pack(string.match("abc", "b?")), pack(""))

-- ---------------------------------------------------------------- %b
eqret("balance 1", pack(string.match("(a(b)c)", "%b()")), pack("(a(b)c)"))
eqret("balance 2", pack(string.find("xx(a(b)c)yy", "%b()")), pack(3, 9))
eqret("balance 3", pack(string.match("a[b]c", "%b[]")), pack("[b]"))
eqret("balance 4", pack(string.match("abc", "%b()")), pack(nil))
eqret("balance 5", pack(string.gsub("f(a(b)c)g", "%b()", "<>")), pack("f<>g", 1))
expect_error("balance err 1", string.match, "abc", "%b(")
expect_error("balance err 2", string.match, "abc", "%b")

-- ---------------------------------------------------------------- %f
eqret("frontier 1", pack(string.find("hello world", "%f[%w]%w+")), pack(1, 5))
eqret("frontier 2", pack(string.find("hello world", "%f[%w]%w+", 2)), pack(7, 11))
eqret("frontier 3", pack(string.gsub("THE (quick) fox", "%f[%a]%a+", string.upper)),
      pack("THE (QUICK) FOX", 3))
eqret("frontier 4", pack(string.find("abc ", "%f[%A]")), pack(4, 3))
eqret("frontier 5", pack(string.find("abc", "%f[%z]")), pack(4, 3))
eqret("frontier 6", pack(string.find("abc", "%f[%a]")), pack(1, 0))
expect_error("frontier err", string.match, "abc", "%f")

-- ---------------------------------------------------------------- classes
eq(string.match("abc123", "%a+"), "abc", "class a")
eq(string.match("abc123", "%d+"), "123", "class d")
eq(string.match("abc123", "%w+"), "abc123", "class w")
eq(string.match("abc123", "%W"), nil, "class W")
eq(string.match("abc 123", "%s"), " ", "class s")
eq(string.match("abc!", "%p"), "!", "class p")
eq(string.match("ABC", "%u+"), "ABC", "class u")
eq(string.match("abc", "%l+"), "abc", "class l")
eq(string.match("xyz", "%x"), nil, "class x no")
eq(string.match("9", "%x"), "9", "class x yes")
eq(string.match("a\0b", "%z"), "\0", "class z")
eqret("find class z", pack(string.find("a\0b", "%z")), pack(2, 2))
eq(string.match("abc1", "%A"), "1", "class A")
eq(string.match("abc", "%D"), "a", "class D")
eq(string.match("[]", "%p+"), "[]", "class punct brackets")
eq(string.match("a-b", "[a%-b]+"), "a-b", "bracket escaped dash")
eq(string.match("abc", "[a-c]+"), "abc", "bracket range")
eq(string.match("xyz", "[a-c]+"), nil, "bracket range no")
eq(string.match("abc", "[^a]+"), "bc", "bracket negated")
eq(string.match("a]c", "[]]"), "]", "bracket leading close")
eq(string.match("a^c", "[%^]"), "^", "bracket escaped caret")
eq(string.match("-", "[a-c%-]+"), "-", "bracket dash class")
eq(string.match("abc", "[^%a]"), nil, "bracket negated class")
eq(string.match("a1", "[^%a]"), "1", "bracket negated class 2")
eq(string.match("a1", "[%a%d]+"), "a1", "bracket two classes")

-- ---------------------------------------------------------------- malformed patterns
expect_error("pat pct", string.find, "abc", "%")
expect_error("pat [", string.find, "abc", "[")
expect_error("pat [^", string.find, "abc", "[^")
expect_error("pat unfinished capture", string.match, "abc", "(")
expect_error("pat invalid pattern capture", string.match, "abc", ")")
expect_error("pat invalid capture index", string.match, "abc", "%1")
expect_error("pat too many captures", string.match, "a", string.rep("()", 33))
eqret("pat 32 captures", pack(select('#', string.match("a", string.rep("()", 32)))),
      pack(32))

-- ---------------------------------------------------------------- gmatch
local r = {}
for w in string.gmatch("one two  three", "%a+") do r[#r + 1] = w end
eq(#r, 3, "gmatch words count")
eq(r[1], "one", "gmatch word 1")
eq(r[2], "two", "gmatch word 2")
eq(r[3], "three", "gmatch word 3")

local r2 = {}
for k, v in string.gmatch("a=1,b=2", "(%w+)=(%w+)") do r2[#r2 + 1] = k .. ":" .. v end
eq(#r2, 2, "gmatch captures count")
eq(r2[1], "a:1", "gmatch captures 1")
eq(r2[2], "b:2", "gmatch captures 2")

local r3 = {}
for x in string.gmatch("ab", "") do r3[#r3 + 1] = x end
eq(#r3, 3, "gmatch empty pattern count")
eq(r3[1], "", "gmatch empty 1")
eq(r3[2], "", "gmatch empty 2")
eq(r3[3], "", "gmatch empty 3")

local r4 = {}
for x in string.gmatch("abc", "^a") do r4[#r4 + 1] = x end
eq(#r4, 0, "gmatch caret is not anchor")

local it = string.gmatch("a", "a")
eq(it(), "a", "gmatch iterator 1")
eq(it(), nil, "gmatch iterator done")
eq(it(), nil, "gmatch iterator stays done")

local r5 = {}
for w in string.gfind("x y", "%a+") do r5[#r5 + 1] = w end
eq(#r5, 2, "gfind alias count")
eq(r5[1], "x", "gfind alias 1")
eq(r5[2], "y", "gfind alias 2")
eq(string.gfind, string.gmatch, "gfind equals gmatch")

-- ---------------------------------------------------------------- gsub
eqret("gsub 1", pack(string.gsub("hello world", "o", "0")), pack("hell0 w0rld", 2))
eqret("gsub 2", pack(string.gsub("hello", "l+", "L")), pack("heLo", 1))
eqret("gsub 3", pack(string.gsub("abc", "%a", "%0%0")), pack("aabbcc", 3))
eqret("gsub 4", pack(string.gsub("abc", "(b)", "<%1>")), pack("a<b>c", 1))
eqret("gsub 5", pack(string.gsub("abc", "()b()", "(%1,%2)")), pack("a(2,3)c", 1))
eqret("gsub 6", pack(string.gsub("abc", "%w", function(c) return string.upper(c) end)),
      pack("ABC", 3))
eqret("gsub 7", pack(string.gsub("abc", "%a", {a = "X", b = false})), pack("Xbc", 3))
eqret("gsub 8", pack(string.gsub("abc", "^a", "X")), pack("Xbc", 1))
eqret("gsub 9", pack(string.gsub("aaa", "a", "b", 2)), pack("bba", 2))
eqret("gsub 10", pack(string.gsub("aaa", "a", "b", 0)), pack("aaa", 0))
eqret("gsub 11", pack(string.gsub("aaa", "a", "b", -1)), pack("aaa", 0))
eqret("gsub 12", pack(string.gsub("abc", "", "-")), pack("-a-b-c-", 4))
eqret("gsub 13", pack(string.gsub("abc", "x*", "-")), pack("-a-b-c-", 4))
eqret("gsub 14", pack(string.gsub("abc", "(a)(b)", "%2%1")), pack("bac", 1))
eqret("gsub 15", pack(string.gsub("abc", "b", "%%")), pack("a%c", 1))
eqret("gsub 16", pack(string.gsub("abc", "b", "%z")), pack("azc", 1))
eqret("gsub 17", pack(string.gsub("abcabc", "abc", "x", 1)), pack("xabc", 1))
eqret("gsub 18", pack(string.gsub("", "", "-")), pack("-", 1))
eqret("gsub 19", pack(string.gsub("abc", "^", "X")), pack("Xabc", 1))
local g = string.gsub("hello", "l", "%")
eq(#g, 5, "gsub trailing pct length") -- "he" .. NUL .. NUL .. "o"
local g2 = string.gsub("hello", "l", "%")
eq(string.byte(g2, 3), 0, "gsub trailing pct nul 1")
eq(string.byte(g2, 4), 0, "gsub trailing pct nul 2")
expect_error("gsub bad replacement", string.gsub, "abc", "a", {a = {}})
-- with no captures, %1 behaves like %0 (the whole match); %2 is invalid
eqret("gsub pct1 no capture", pack(string.gsub("abc", "b", "%1")), pack("abc", 1))
expect_error("gsub no capture", string.gsub, "abc", "b", "%2")

-- ---------------------------------------------------------------- format: integers
eq(string.format("%d", 42), "42", "fmt d")
eq(string.format("%i", -42), "-42", "fmt i")
eq(string.format("%d", 3.9), "3", "fmt d trunc")
eq(string.format("%d", -3.9), "-3", "fmt d trunc neg")
eq(string.format("%5d", 42), "   42", "fmt width d")
eq(string.format("%-5d|", 42), "42   |", "fmt left d")
eq(string.format("%05d", 42), "00042", "fmt zero pad d")
eq(string.format("%+d", 42), "+42", "fmt plus d")
eq(string.format("% d", 42), " 42", "fmt space d")
eq(string.format("%.3d", 5), "005", "fmt precision d")
eq(string.format("%.0d", 0), "", "fmt precision zero")
eq(string.format("%5.3d", 5), "  005", "fmt width precision d")
eq(string.format("%05.3d", 5), "  005", "fmt zero flag ignored with precision")
eq(string.format("%d", 2147483648), "2147483648", "fmt d large")
eq(string.format("%x", 255), "ff", "fmt x")
eq(string.format("%X", 255), "FF", "fmt X")
eq(string.format("%#x", 255), "0xff", "fmt #x")
eq(string.format("%#X", 255), "0XFF", "fmt #X")
eq(string.format("%#x", 0), "0", "fmt #x zero")
eq(string.format("%08x", 255), "000000ff", "fmt 0x")
eq(string.format("%#08x", 255), "0x0000ff", "fmt #0x")
eq(string.format("%o", 8), "10", "fmt o")
eq(string.format("%#o", 8), "010", "fmt #o")
eq(string.format("%u", 42), "42", "fmt u")
eq(string.format("%u", -1), "18446744073709551615", "fmt u negative")
eq(string.format("%x", -1), "ffffffffffffffff", "fmt x negative")
eq(string.format("%c", 65), "A", "fmt c")
eq(string.format("%c", 97.9), "a", "fmt c float")
eq(string.format("%5c", 65), "    A", "fmt 5c")
eq(string.format("%-5c|", 65), "A    |", "fmt -5c")
eq(string.format("%c", 0), "", "fmt c nul")
eq(string.format("%c", 256), "", "fmt c 256")
eq(string.format("%c", 321), "A", "fmt c 321")

-- ---------------------------------------------------------------- format: strings
eq(string.format("%s", "abc"), "abc", "fmt s")
eq(string.format("%5s", "ab"), "   ab", "fmt 5s")
eq(string.format("%-5s|", "ab"), "ab   |", "fmt -5s")
eq(string.format("%.2s", "abc"), "ab", "fmt .2s")
eq(string.format("%5.2s|", "abc"), "   ab|", "fmt 5.2s")
eq(string.format("%s", 12), "12", "fmt s number")
eq(string.format("%%"), "%", "fmt %%")
eq(string.format("a%%b"), "a%b", "fmt a%%b")
eq(string.format(""), "", "fmt empty")
eq(string.format("%s%s", "a", "b"), "ab", "fmt two s")
eq(#string.format("%s", string.rep("x", 100)), 100, "fmt s long")
eq(string.format("%s", string.rep("x", 99)), string.rep("x", 99), "fmt s 99")
eq(string.format("%s", "a\0b"), "a", "fmt s short nul truncates")
local longnul = "x" .. string.rep("y", 98) .. "\0z" -- length 101
local lf = string.format("%s", longnul)
eq(#lf, 101, "fmt s long keeps nul length")
eq(string.byte(lf, 100), 0, "fmt s long keeps nul byte")
eq(string.byte(lf, 101), 122, "fmt s long keeps trailing byte")
eq(string.format("%q", "abc"), '"abc"', "fmt q")
eq(string.format("%q", 'a"b'), '"a\\"b"', "fmt q quote")
eq(string.format("%q", "a\\b"), '"a\\\\b"', "fmt q backslash")
eq(string.format("%q", "a\nb"), '"a\\\nb"', "fmt q newline")
eq(string.format("%q", "a\rb"), '"a\\rb"', "fmt q cr")
eq(string.format("%q", "a\0b"), '"a\\000b"', "fmt q nul")
eq(string.format("%q", 12), '"12"', "fmt q number")
eq(string.format("%q", ""), '""', "fmt q empty")

-- ---------------------------------------------------------------- format: floats
eq(string.format("%f", 3.5), "3.500000", "fmt f")
eq(string.format("%.2f", 3.14159), "3.14", "fmt .2f")
eq(string.format("%.0f", 2.5), "2", "fmt .0f tie even")
eq(string.format("%.0f", 3.5), "4", "fmt .0f tie even 2")
eq(string.format("%8.2f", 3.14159), "    3.14", "fmt 8.2f")
eq(string.format("%-8.2f|", 3.14159), "3.14    |", "fmt -8.2f")
eq(string.format("%08.2f", 3.14159), "00003.14", "fmt 08.2f")
eq(string.format("%+.2f", 3.14159), "+3.14", "fmt +.2f")
eq(string.format("% .2f", 3.14159), " 3.14", "fmt space .2f")
eq(string.format("%.2f", -3.14159), "-3.14", "fmt neg .2f")
eq(string.format("%.2f", 0.0), "0.00", "fmt zero f")
-- compute -0.0 at runtime: a `-0.0` literal may be folded/deduplicated
-- against an earlier `0.0` constant by the compiler (as in C Lua 5.1)
local zero = 0
local negzero = -zero
eq(string.format("%.2f", negzero), "-0.00", "fmt negzero f")
eq(string.format("%f", 1 / 0), "inf", "fmt inf")
eq(string.format("%f", -1 / 0), "-inf", "fmt -inf")
eq(string.format("%.2f", 1e20), "100000000000000000000.00", "fmt big f")
eq(string.format("%e", 1234.5678), "1.234568e+03", "fmt e")
eq(string.format("%E", 1234.5678), "1.234568E+03", "fmt E")
eq(string.format("%.2e", 0.000123), "1.23e-04", "fmt .2e")
eq(string.format("%.0e", 1234.5678), "1e+03", "fmt .0e")
eq(string.format("%10.2e", 1234.5678), "  1.23e+03", "fmt 10.2e")
eq(string.format("%g", 1234.5678), "1234.57", "fmt g")
eq(string.format("%g", 0.000012345), "1.2345e-05", "fmt g small")
eq(string.format("%g", 100000), "100000", "fmt g 1e5")
eq(string.format("%g", 1000000), "1e+06", "fmt g 1e6")
eq(string.format("%g", 0), "0", "fmt g zero")
eq(string.format("%g", 1.0), "1", "fmt g one")
eq(string.format("%g", -1.0), "-1", "fmt g -one")
eq(string.format("%.3g", 1234.5678), "1.23e+03", "fmt .3g")
eq(string.format("%.10g", 1234.5678), "1234.5678", "fmt .10g")
eq(string.format("%G", 0.000012345), "1.2345E-05", "fmt G")
eq(string.format("%#.3g", 1.0), "1.00", "fmt #.3g")
eq(string.format("%#g", 1.0), "1.00000", "fmt #g")
eq(string.format("%.1g", 100), "1e+02", "fmt .1g")
eq(string.format("%.15g", 1 / 3), "0.333333333333333", "fmt .15g")
eq(string.format("%.14g", 2 ^ 53), "9.007199254741e+15", "fmt .14g 2^53")

-- ---------------------------------------------------------------- format: errors/misc
expect_error("fmt repeated flags", string.format, "%------d", 1)
expect_error("fmt long width", string.format, "%123d", 1)
expect_error("fmt long precision", string.format, "%.123f", 1)
expect_error("fmt bad conversion", string.format, "%y", 1)
expect_error("fmt missing argument", string.format, "%d")
expect_error("fmt nil for s", string.format, "%s", nil)
expect_error("fmt boolean for s", string.format, "%s", true)
eq(string.format("%d-%s-%d", 1, "x", 2), "1-x-2", "fmt multiple")
eq(string.format("%5.1f%%", 99.5), " 99.5%", "fmt combined")
eq(string.format("%s", "%%"), "%%", "fmt s with percents")

-- ---------------------------------------------------------------- metatable / methods
eq(getmetatable("").__index, string, "string metatable __index")
eq(getmetatable("abc").__index, string, "string metatable __index 2")
eq(("abc").len, string.len, "string field lookup")
eq(("abc").sub, string.sub, "string field lookup 2")
-- `:` method syntax currently hits a core VM bug (OP_SELF uses RA instead
-- of RB as the object), so only exercise it when the core works.
local method_ok = pcall(function()
  local s = "abc"
  local x = s:upper()
  return x == "ABC"
end)
if method_ok then
  eq(("abc"):len(), 3, "method len")
  eq(("abc"):sub(2), "bc", "method sub")
  eq(("abc"):rep(2), "abcabc", "method rep")
  eq(("AbC"):lower(), "abc", "method lower")
  eq(("AbC"):upper(), "ABC", "method upper")
  eq(("abc"):find("b"), 2, "method find")
  eq(("abc"):byte(2), 98, "method byte")
else
  print("NOTE: skipping ':' method-call checks -- core lua_vm.rs OP_SELF bug " ..
        "(uses RA instead of RB as object)")
end

-- ---------------------------------------------------------------- argument errors
-- (function names show up as '?' until lua_getinfo "n" is implemented in the
-- core, so only check the stable parts of the message)
expect_error_contains("argerr rep", "bad argument #1", string.rep)
expect_error_contains("argerr rep 2", "string expected, got no value", string.rep)
expect_error_contains("argerr sub", "bad argument #1", string.sub)
expect_error_contains("argerr format", "bad argument #2", string.format, "%d", {})
expect_error_contains("argerr format 2", "number expected, got table",
                      string.format, "%d", {})

-- ---------------------------------------------------------------- dump
expect_error("dump C function", string.dump, print)
local dok, dres = pcall(string.dump, function() return 1 end)
print("string.dump(lua function): ok=" .. tostring(dok) .. " type=" .. type(dres))
if dok then
  eq(type(dres), "string", "dump returns string")
  eq(string.sub(dres, 1, 4), "\27Lua", "dump signature")
end

-- ---------------------------------------------------------------- summary
if failures == 0 then
  print("string tests passed (" .. checks .. " checks)")
else
  print("STRING TESTS FAILED: " .. failures .. " of " .. checks .. " checks")
end
