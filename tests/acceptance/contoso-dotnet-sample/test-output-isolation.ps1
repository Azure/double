#Requires -Version 7
[CmdletBinding()]
param([Parameter(Mandatory)] [string] $ScratchDirectory)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# The runner is real; Podman reports a sample that stops before writing any readiness output.
function podman {
    $global:LASTEXITCODE = 0
    switch ($args[0]) {
        'image' { return }
        'volume' { return }
        'pod' {
            if ($args[1] -eq 'exists') { $global:LASTEXITCODE = 1 }
            return
        }
        'run' {
            if ($args -notcontains '--detach') { throw 'The browser started after an early app exit.' }
            $mount = $args[([array]::IndexOf($args, '--volume') + 1)]
            $directory = $mount -replace ':/run/sample(?::.*)?$', ''
            Set-Content -LiteralPath (Join-Path $directory 'app-exit') -Value 42
            return
        }
        default { throw "Unexpected Podman command: $($args[0])" }
    }
}

$parent = (New-Item -ItemType Directory -Path (
    Join-Path $ScratchDirectory "contoso-isolation-$([guid]::NewGuid().ToString('N'))"
)).FullName
try {
    $stale = @{
        'sample.log'   = "with the password stale-test-placeholder`nContoso Expenses is ready"
        'app-exit'     = '0'
        'browser-exit' = '0'
        'browser.log'  = 'All 16 checks passed.'
    }
    foreach ($entry in $stale.GetEnumerator()) {
        Set-Content -LiteralPath (Join-Path $parent $entry.Key) -Value $entry.Value
    }
    $results = foreach ($run in 1..2) {
        $output = & (Join-Path $PSScriptRoot 'run.ps1') -SampleImage fixture -BrowserImage fixture -OutputDirectory $parent 6>&1
        $status = $LASTEXITCODE
        $text = $output -join "`n"
        if ($status -ne 1 -or $text -notmatch 'FAIL .*before it was ready, with exit status 42') {
            throw "Run ${run}: expected the current app's early failure, got exit $status.`n$text"
        }
        $result = [regex]::Match($text, '(?m)^Results: (.+)$').Groups[1].Value.Trim()
        if (-not $result -or (Split-Path (Split-Path $result -Parent) -Parent) -ne $parent) {
            throw "Run ${run}: receipts are not inside a private child of the supplied parent: $result"
        }
        $result
    }
    if ($results[0] -eq $results[1]) { throw 'Run 2 reused the receipts directory.' }
    foreach ($entry in $stale.GetEnumerator()) {
        if ((Get-Content -Raw -LiteralPath (Join-Path $parent $entry.Key)).TrimEnd() -ne $entry.Value) {
            throw "The runner changed the caller's stale $($entry.Key)."
        }
    }
    Write-Host 'PASS two distinct runs ignored stale readiness and exit receipts and left them unchanged.'
} finally {
    Remove-Item -LiteralPath $parent -Recurse
}
