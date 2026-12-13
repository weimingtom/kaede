param([string]$files)
$ErrorActionPreference = 'Continue'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$exe = (Resolve-Path "rust\target\debug\lua.exe").Path
$dir = (Resolve-Path "rust\tests\lua51").Path
$files = if ($files) { $files -split "[,\s]+" } else { @() }
if ($files.Count -eq 0) {
    $files = @('api.lua','attrib.lua','calls.lua','code.lua','constructs.lua','db.lua','errors.lua','events.lua','files.lua','literals.lua','locals.lua','math.lua','nextvar.lua','pm.lua','sort.lua','strings.lua','vararg.lua')
}
foreach ($f in $files) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.Arguments = "`"$f`""
    $psi.WorkingDirectory = $dir
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.UseShellExecute = $false
    $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    $p = [System.Diagnostics.Process]::Start($psi)
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    if (-not $p.WaitForExit(20000)) {
        try { $p.Kill($true) } catch { }
        "TIMEOUT  $f"
        continue
    }
    $out = $outTask.Result
    $err = $errTask.Result
    if ($p.ExitCode -eq 0) { "PASS     $f" }
    else {
        "FAIL($($p.ExitCode)) $f"
        $msg = ($err + $out).Trim()
        if ($msg.Length -gt 500) { $msg = $msg.Substring(0,500) }
        "         $($msg -replace "`r?`n","`n         ")"
    }
}
