#Requires -Version 7
<#
.SYNOPSIS
Runs released Azure clients against plain-HTTP endpoints and checks each
outcome against cases.json.

.DESCRIPTION
Builds the Python and .NET probe images, pulls the released Azure CLI image,
and starts a Podman pod with no network access. Inside the pod, a plain-HTTP
stand-in listens on 127.0.0.1, and the name double.test resolves to the same
address. The run checks that the stand-in is reachable and that Azure
Resource Manager is not. Each probe suite then points released clients at
the stand-in and reports one outcome per probe.

The run passes when the suites report exactly the probe IDs in cases.json,
each with the expected outcome and detail, and every client reports the
package versions that cases.json names.

.PARAMETER PipIndexUrl
Python package index that the Python image installs from. Empty uses pip's
default index.

.PARAMETER NuGetSource
NuGet v3 source that the .NET image restores from. Empty uses NuGet's default
source.

.PARAMETER BuildOption
Extra options passed to every podman build command.

.PARAMETER OutputDirectory
Directory for results.json, each suite's raw output, the boundary check's
output, and the stand-in's request log. Defaults to a new directory under the
system temporary directory.
#>
[CmdletBinding()]
param(
    [string] $PipIndexUrl = '',
    [string] $NuGetSource = '',
    [string[]] $BuildOption = @(),
    [string] $OutputDirectory = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = $PSScriptRoot
$expected = Get-Content -Raw (Join-Path $root 'cases.json') | ConvertFrom-Json -AsHashtable
$cliImage = 'mcr.microsoft.com/azure-cli:' + $expected.versions.'azure-cli'.'azure-cli'
$runId = [Guid]::NewGuid().ToString('N').Substring(0, 8)
$port = Get-Random -Minimum 20000 -Maximum 60000
$pod = "client-endpoints-$runId"
if (-not $OutputDirectory) {
    $OutputDirectory = Join-Path ([IO.Path]::GetTempPath()) $pod
}
$OutputDirectory = (New-Item -ItemType Directory -Force -Path $OutputDirectory).FullName

function Invoke-Podman {
    & podman @args
    if ($LASTEXITCODE -ne 0) {
        throw "podman $($args[0]) failed with exit code $LASTEXITCODE"
    }
}

# Tags an image by the content of its build directory, so an unchanged
# directory reuses the image from an earlier run.
function Get-ContentTag([string] $directory) {
    $hash = [Security.Cryptography.IncrementalHash]::CreateHash('SHA256')
    foreach ($file in Get-ChildItem -File -Path $directory | Sort-Object Name) {
        $hash.AppendData([Text.Encoding]::UTF8.GetBytes($file.Name + "`n"))
        $hash.AppendData([IO.File]::ReadAllBytes($file.FullName))
    }
    [Convert]::ToHexString($hash.GetHashAndReset()).Substring(0, 12).ToLowerInvariant()
}

function Build-Image([string] $name, [string[]] $buildArguments) {
    $directory = Join-Path $root $name
    $image = "localhost/client-endpoints-${name}:$(Get-ContentTag $directory)"
    & podman image exists $image
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Building $image"
        Invoke-Podman build --quiet --tag $image @buildArguments @BuildOption $directory | Out-Null
    }
    $image
}

$pythonArguments = if ($PipIndexUrl) { @('--build-arg', "PIP_INDEX_URL=$PipIndexUrl") } else { @() }
$dotnetArguments = if ($NuGetSource) { @('--build-arg', "NUGET_SOURCE=$NuGetSource") } else { @() }
$pythonImage = Build-Image 'python' $pythonArguments
$dotnetImage = Build-Image 'dotnet' $dotnetArguments
& podman image exists $cliImage
if ($LASTEXITCODE -ne 0) {
    Invoke-Podman pull --quiet $cliImage | Out-Null
}

# A pod with no network has only a loopback interface. The pod doesn't write
# its own hosts file; each container mounts this one so double.test resolves
# to the stand-in.
$hostsFile = Join-Path $OutputDirectory 'hosts'
[IO.File]::WriteAllText($hostsFile, "127.0.0.1 localhost $($expected.fixtures.named_host)`n::1 localhost`n")
$environment = @(
    '--env', "PROBE_TENANT_ID=$($expected.fixtures.tenant_id)"
    '--env', "PROBE_CLIENT_ID=$($expected.fixtures.client_id)"
    '--env', "PROBE_SUBSCRIPTION_ID=$($expected.fixtures.subscription_id)"
    '--env', "PROBE_USER_ID=$($expected.fixtures.user_id)"
    '--env', "PROBE_NAMED_HOST=$($expected.fixtures.named_host)"
    '--env', "PROBE_PORT=$port"
)
$common = @('--pod', $pod, '--volume', "${hostsFile}:/etc/hosts:ro") + $environment

$results = @{}
$versions = @{}
try {
    Invoke-Podman pod create --name $pod --network none --no-hosts | Out-Null
    Invoke-Podman run --detach --name "$pod-stand-in" @common $pythonImage python /probes/stand_in.py | Out-Null
    $deadline = (Get-Date).AddSeconds(30)
    while (-not ((& podman logs "$pod-stand-in" 2>&1) -match '"ready": true')) {
        if ((Get-Date) -gt $deadline) {
            throw 'The stand-in did not report ready within 30 seconds.'
        }
        Start-Sleep -Milliseconds 250
    }

    # Checks the pod's boundary before any probe runs: a connection to the
    # stand-in succeeds, and connections to Azure Resource Manager by name and
    # by address fail.
    $azureAddress = try { [Net.Dns]::GetHostAddresses('management.azure.com') | Where-Object AddressFamily -eq 'InterNetwork' | Select-Object -First 1 } catch { $null }
    $boundary = & podman run --rm @common $pythonImage python -c @"
import socket, sys
socket.create_connection(('127.0.0.1', $port), timeout=5).close()
print('stand-in reachable')
for target in [('management.azure.com', 443)] + ([('$azureAddress', 443)] if '$azureAddress' else []):
    try:
        socket.create_connection(target, timeout=5).close()
    except OSError as error:
        print(f'{target[0]} unreachable: {type(error).__name__}')
    else:
        sys.exit(f'{target[0]} reachable')
"@ 2>&1
    $boundary | ForEach-Object { "$_" } | Set-Content -Path (Join-Path $OutputDirectory 'boundary.log')
    if ($LASTEXITCODE -ne 0) {
        throw "The pod's network boundary check failed: $($boundary -join ' ')"
    }
    $boundary | ForEach-Object { Write-Host "Boundary: $_" }

    $suites = [ordered]@{
        python      = @($pythonImage, 'python', '/probes/probes.py')
        dotnet      = @($dotnetImage)
        'azure-cli' = @('--volume', "$(Join-Path $root 'azure-cli'):/probes:ro", '--entrypoint', 'bash', $cliImage, '/probes/probes.sh')
    }
    foreach ($suite in $suites.Keys) {
        Write-Host "Running $suite probes"
        $output = & podman run --rm @common @($suites[$suite]) 2>&1
        $output | ForEach-Object { "$_" } | Set-Content -Path (Join-Path $OutputDirectory "$suite.log")
        foreach ($line in $output | Where-Object { "$_".StartsWith('{') }) {
            $record = "$line" | ConvertFrom-Json -AsHashtable
            if ($record.ContainsKey('versions')) {
                $versions[$suite] = $record.versions
            } else {
                $results[$record.id] = $record
            }
        }
    }
} finally {
    & podman logs "$pod-stand-in" 2>&1 | ForEach-Object { "$_" } | Set-Content -Path (Join-Path $OutputDirectory 'stand-in.log')
    & podman pod rm --force $pod 2>&1 | Out-Null
}

$failures = [Collections.Generic.List[string]]::new()

# .NET assemblies report versions as <version>+<source commit>.
foreach ($suite in $expected.versions.Keys) {
    foreach ($package in $expected.versions[$suite].Keys) {
        $want = $expected.versions[$suite][$package]
        $reported = if ($versions.ContainsKey($suite)) { $versions[$suite][$package] } else { $null }
        if ("$reported".Split('+')[0] -ne $want) {
            $failures.Add("$suite $package version: expected $want, reported $reported")
        }
    }
}

$rows = foreach ($case in $expected.cases) {
    $actual = $results[$case.id]
    $outcome = if ($actual) { $actual.outcome } else { 'missing' }
    $detail = if ($actual) { $actual.detail } else { '' }
    $match = $outcome -eq $case.expect -and $detail.Contains($case.detail, [StringComparison]::Ordinal)
    if (-not $match) {
        $failures.Add("$($case.id): expected $($case.expect) with '$($case.detail)', got $outcome with '$detail'")
    }
    [pscustomobject]@{ Probe = $case.id; Expected = $case.expect; Outcome = $outcome; Match = $match; Detail = $detail }
}
foreach ($id in $results.Keys | Where-Object { $_ -notin $expected.cases.id }) {
    $failures.Add("${id}: reported but not in cases.json")
}

[ordered]@{ port = $port; versions = $versions; results = $rows } |
    ConvertTo-Json -Depth 5 |
    Set-Content -Path (Join-Path $OutputDirectory 'results.json')

$rows | Format-Table -Property Probe, Expected, Outcome, Match -AutoSize | Out-String -Width 200 | Write-Host
foreach ($suite in $versions.Keys | Sort-Object) {
    Write-Host ("{0}: {1}" -f $suite, (($versions[$suite].GetEnumerator() | Sort-Object Key | ForEach-Object { "$($_.Key) $($_.Value)" }) -join ', '))
}
Write-Host "Results: $OutputDirectory"
if ($failures.Count -gt 0) {
    $failures | ForEach-Object { Write-Host "FAIL $_" }
    Write-Host "$($failures.Count) check(s) failed."
    exit 1
}
Write-Host "All $($rows.Count) probes matched cases.json, and every client reported the expected versions."
