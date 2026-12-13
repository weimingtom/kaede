-- Extra edge-case tests for the string library
local failures = 0
local checks = 0
local function fail(msg) failures = failures + 1 print("FAIL: " .. msg) end
local function eq(got, expected, msg)
  checks = checks + 1
  if got ~= expected then
    fail((msg or "eq") .. " -- expected [" .. tostring(expected) ..
         "] got [" .. tostring(got) .. "]")
  end
end
local function pack(...) return {n = select('#', ...), ...} end
local function eqret(msg, got, expected)
  checks = checks + 1
  if got.n ~= expected.n then
    fail(msg .. " -- expected " .. expected.n .. " values, got " .. got.n); return
  end
  for i = 1, expected.n do
    if got[i] ~= expected[i] then
      fail(msg .. " -- value #" .. i .. " expected [" .. tostring(expected[i]) ..
           "] got [" .. tostring(got[i]) .. "]"); return
    end
  end
end

-- escaped magic characters
eqret("esc dot", pack(string.find("a.b", "%.")), pack(2, 2))
eqret("esc pct", pack(string.find("a%b", "%%")), pack(2, 2))
eqret("esc paren", pack(string.find("a(b", "%(")), pack(2, 2))
eqret("esc rparen", pack(string.find("a)b", "%)")), pack(2, 2))
eqret("esc bracket", pack(string.find("a[b", "%[")), pack(2, 2))
eqret("esc rbracket", pack(string.find("a]b", "%]")), pack(2, 2))
eqret("esc minus", pack(string.find("a-b", "%-")), pack(2, 2))
eqret("esc plus", pack(string.find("a+b", "%+")), pack(2, 2))
eqret("esc star", pack(string.find("a*b", "%*")), pack(2, 2))
eqret("esc question", pack(string.find("a?b", "%?")), pack(2, 2))
eqret("esc caret", pack(string.find("a^b", "%^")), pack(2, 2))
eqret("esc dollar", pack(string.find("a$b", "%$")), pack(2, 2))
eqret("class esc minus", pack(string.match("a-b", "[%-]")), pack("-"))
eqret("class esc pct", pack(string.match("a%b", "[%%]")), pack("%"))
eqret("class esc rbracket", pack(string.match("a]b", "[%]]")), pack("]"))
eqret("class esc caret", pack(string.match("a^b", "[%^]")), pack("^"))
eqret("class mixed", pack(string.find("x1a!", "[%a%d]+")), pack(1, 3))
eqret("class not space", pack(string.match("a b", "[^%s]+")), pack("a"))

-- quantifiers apply to one item only (no group quantification in 5.1)
eqret("group plus", pack(string.find("xab+y", "(ab)+")), pack(2, 4, "ab"))
eqret("group star", pack(string.find("xababz", "(ab)*")), pack(nil))
eqret("group repeated", pack(string.find("xababz", "(ab)(ab)")), pack(2, 5, "ab", "ab"))

-- greedy / lazy behaviour
eqret("greedy", pack(string.match("<<abc>>", "<(.*)>")), pack("<abc>"))
eqret("lazy", pack(string.match("<<abc>>", "<(.-)>")), pack("<abc"))
eqret("greedy all", pack(string.match("aaa", "a*")), pack("aaa"))
eqret("lazy all", pack(string.match("aaa", "a*-")), pack(nil))

-- gmatch iterators are independent
local i1 = string.gmatch("abc", "%a")
local i2 = string.gmatch("abc", "%a")
eq(i1(), "a", "iter1 a")
eq(i2(), "a", "iter2 a")
eq(i1(), "b", "iter1 b")
eq(i2(), "b", "iter2 b")
eq(i1(), "c", "iter1 c")
eq(i2(), "c", "iter2 c")
eq(i1(), nil, "iter1 done")
eq(i2(), nil, "iter2 done")

-- gmatch with captures and position captures
local k1, k2 = string.gmatch("a=1", "(%a)=(%d)")()
eq(k1, "a", "gmatch cap a")
eq(k2, "1", "gmatch cap 1")
local p1 = string.gmatch("abc", "()b")()
eq(p1, 2, "gmatch position capture")

-- gsub with function replacements: nil/false keep text, numbers stringified
eqret("gsub fn nil", pack(string.gsub("abc", "%a", function() return nil end)),
      pack("abc", 3))
eqret("gsub fn false", pack(string.gsub("abc", "%a", function() return false end)),
      pack("abc", 3))
eqret("gsub fn number", pack(string.gsub("abc", "%a", function() return 7 end)),
      pack("777", 3))
eqret("gsub fn captures", pack(string.gsub("a1b2", "(%a)(%d)",
      function(a, d) return d .. a end)), pack("1a2b", 2))
-- gsub table with number value
eqret("gsub table number", pack(string.gsub("a", "a", {a = 5})), pack("5", 1))
-- gsub replacement "%0" and "%%"
eqret("gsub pct0", pack(string.gsub("ab", "a", "[%0]")), pack("[a]b", 1))
eqret("gsub pctesc", pack(string.gsub("ab", "a", "%%")), pack("%b", 1))
-- anchored gsub stops after first attempt
eqret("gsub anchored no", pack(string.gsub("ba", "^a", "X")), pack("ba", 0))
-- gsub with position captures in replacement
eqret("gsub positions", pack(string.gsub("abc", "()b()", "%1-%2")), pack("a2-3c", 1))

-- find / match with init and special cases
eqret("find init 0", pack(string.find("abc", "a", 0)), pack(1, 1))
eqret("find init -10", pack(string.find("abc", "a", -10)), pack(1, 1))
eqret("find init exact len", pack(string.find("abc", "c", 3)), pack(3, 3))
eqret("find init past", pack(string.find("abc", "c", 4)), pack(nil))
eqret("find dollar init", pack(string.find("abc", "$", 2)), pack(4, 3))
eqret("match empty init", pack(string.match("abc", "", 2)), pack(""))
eqret("match empty init end", pack(string.match("abc", "", 4)), pack(""))
eqret("match empty init past", pack(string.match("abc", "", 5)), pack(""))

-- %b with different delimiters and nesting
eqret("bal braces", pack(string.match("x{a{b}c}y", "%b{}")), pack("{a{b}c}"))
eqret("bal angle", pack(string.match("<a<b>c>", "%b<>")), pack("<a<b>c>"))
eqret("bal same", pack(string.match("xaaay", "%baa")), pack("aa"))
-- %b where opening equals closing text
eqret("bal not found", pack(string.match("xyz", "%b{}")), pack(nil))

-- %f edge cases
eqret("front start word", pack(string.find("word", "%f[%a]")), pack(1, 0))
eqret("front end word", pack(string.find("word", "%f[%A]")), pack(5, 4))
eqret("front space", pack(string.find("a b", "%f[%s]")), pack(2, 1))
eqret("front no", pack(string.find("ab", "%f[%d]")), pack(nil))
-- %f followed by pattern
eqret("front follow", pack(string.find("abc def", "%f[%a]%a+")), pack(1, 3))

-- patterns with embedded NUL in the pattern are NUL-terminated
eqret("pattern nul", pack(string.find("abc", "[b]\0xyz")), pack(2, 2))
eqret("pattern nul plain", pack(string.find("abc", "b\0xyz")), pack(nil))
eqret("source nul plain", pack(string.find("a\0b", "\0")), pack(2, 2))

-- captures referencing themselves and invalid indexes
eqret("cap ref", pack(string.match("aa", "(a)%1")), pack("a"))
eqret("cap ref 2", pack(string.match("abab", "(ab)%1")), pack("ab"))
eqret("cap ref mismatch", pack(string.match("abac", "(ab)%1")), pack(nil))
eqret("cap pos ref", pack(string.match("abc", "()%1")), pack(nil))
-- too many / unfinished capture errors
local ok1 = pcall(string.match, "a", "(()")
eq(ok1, false, "unfinished capture errors")
local ok2 = pcall(string.match, "a", "())")
eq(ok2, false, "invalid pattern capture errors")

-- format: more integer/float corner cases
eq(string.format("%d", "42"), "42", "fmt d numeric string")
eq(string.format("%d", "0x10"), "16", "fmt d hex string")
eq(string.format("%x", 0), "0", "fmt x zero")
eq(string.format("%o", 0), "0", "fmt o zero")
eq(string.format("%.5o", 8), "00010", "fmt precision o")
eq(string.format("%#.5o", 8), "00010", "fmt #precision o")
eq(string.format("%#o", 0), "0", "fmt #o zero")
eq(string.format("%.0o", 0), "", "fmt .0o zero")
eq(string.format("%#.0o", 0), "0", "fmt #.0o zero")
eq(string.format("%.0x", 0), "", "fmt .0x zero")
eq(string.format("%#.0x", 0), "", "fmt #.0x zero")
eq(string.format("%10.5d", 42), "     00042", "fmt 10.5d")
eq(string.format("%-10.5d|", 42), "00042     |", "fmt -10.5d")
eq(string.format("%+05d", 42), "+0042", "fmt +05d")
eq(string.format("% 05d", 42), " 0042", "fmt space 05d")
eq(string.format("%-+5d|", 42), "+42  |", "fmt -+5d")
eq(string.format("%.3d", -5), "-005", "fmt .3d negative")
eq(string.format("%08.3f", -3.14159), "-003.142", "fmt 08.3f negative")
eq(string.format("%.0f", 1.99), "2", "fmt .0f round")
eq(string.format("%.0f", 1.49), "1", "fmt .0f round down")
eq(string.format("%.6e", 0), "0.000000e+00", "fmt e zero")
eq(string.format("%.6g", 0), "0", "fmt g zero")
eq(string.format("%.1e", 0.05), "5.0e-02", "fmt .1e")
eq(string.format("%.2g", 0.0001234), "0.00012", "fmt .2g fixed style")
eq(string.format("%.2g", 0.00001234), "1.2e-05", "fmt .2g sci style")
eq(string.format("%.17g", 0.1), "0.10000000000000001", "fmt .17g 0.1")
eq(string.format("%.17g", 5e-324), "4.9406564584124654e-324", "fmt .17g subnormal")
eq(string.format("%g", 1e308), "1e+308", "fmt g huge")
eq(string.format("%.0e", 1e308), "1e+308", "fmt .0e huge")
eq(string.format("%.0f", 1e10), "10000000000", "fmt .0f 1e10")
eq(string.format("%.2e", 1e-10), "1.00e-10", "fmt .2e 1e-10")
eq(string.format("%#.0e", 100), "1.e+02", "fmt #.0e")
eq(string.format("%#.0f", 100), "100.", "fmt #.0f")
eq(string.format("%#.0g", 100), "1.e+02", "fmt #.0g")
eq(string.format("%#.0g", 0.5), "0.5", "fmt #.0g 0.5")
-- infinities/nans
eq(string.format("%f", 0 / 0) == string.format("%f", 0 / 0), true, "fmt nan stable")
eq(string.format("%5s", "nan"), "  nan", "fmt nan padding")
eq(string.format("%E", 1 / 0), "INF", "fmt E inf")
eq(string.format("%8f", 1 / 0), "     inf", "fmt width inf")
eq(string.format("%08f", 1 / 0), "     inf", "fmt zero flag ignored for inf")
eq(string.format("%+8f", 1 / 0), "    +inf", "fmt plus inf")
eq(string.format("%-8f|", 1 / 0), "inf     |", "fmt left inf")
eq(string.format("%8E", -1 / 0), "    -INF", "fmt -inf E")

-- format: %s details
local z0 = 0
eq(string.format("%s", -z0), "-0", "fmt s -0")
eq(string.format("%.0s", "abc"), "", "fmt .0s")
eq(string.format("%.0s|", "abc"), "|", "fmt .0s 2")
eq(string.format("%3.5s", "ab"), " ab", "fmt 3.5s")
eq(string.format("%-3.5s|", "ab"), "ab |", "fmt -3.5s")
eq(string.format("%q", "a\001b"), '"a\1b"', "fmt q control char")
eq(string.format("%q", "\255"), '"\255"', "fmt q high byte")
eq(string.format("%q", "a\tb"), '"a\tb"', "fmt q tab")
eq(string.format("%q", "a\vb"), '"a\11b"', "fmt q vtab")

-- format with %% and many items
eq(string.format("%d%%%s%%%f", 1, "x", 2.0), "1%x%2.000000", "fmt mixed pct")
eq(string.format("%s", string.rep("a", 99) .. "\0" .. string.rep("b", 99)),
   string.rep("a", 99) .. "\0" .. string.rep("b", 99), "fmt s long with nul kept")

-- string.dump / load roundtrip
local function add2(a, b) return a + b end
local d = string.dump(add2)
eq(string.sub(d, 1, 4), "\27Lua", "dump signature")
local loaded = loadstring(d)
eq(type(loaded), "function", "dump loads")
if type(loaded) == "function" then
  eq(loaded(3, 4), 7, "dumped function runs")
  local function cat2(a, b) return a .. b end
  eq(loadstring(string.dump(cat2))("a", "b"), "ab", "dumped concat function runs")
end
local okdump = pcall(string.dump, 42)
eq(okdump, false, "dump non-function errors")

if failures == 0 then
  print("string extra tests passed (" .. checks .. " checks)")
else
  print("STRING EXTRA TESTS FAILED: " .. failures .. " of " .. checks .. " checks")
end
