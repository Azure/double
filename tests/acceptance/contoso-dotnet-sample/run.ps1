#Requires -Version 7
<#
.SYNOPSIS
Runs the Contoso Expenses sample against Azure Double and signs two fictional users in and out
through Microsoft Edge. README.md describes how to build both images, each parameter and each
outcome.
#>
[CmdletBinding()]
param(
    [string] $BrowserImage = '',
    [string] $SampleImage = '',
    [string] $OutputDirectory = '',
    [switch] $TrustBrowserProfile
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$repository = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$sample = Join-Path $repository 'samples/contoso-dotnet'
$containerfile = Join-Path $sample '.devcontainer/Containerfile'
$runId = [Guid]::NewGuid().ToString('N')
$pod = "contoso-dotnet-sample-$runId"
$label = "org.azure.double.run=$runId"
if (-not $OutputDirectory) {
    $OutputDirectory = [IO.Path]::GetTempPath()
}

foreach ($required in @((Join-Path $sample 'run.sh'), $containerfile)) {
    if (-not (Test-Path -PathType Leaf $required)) {
        Write-Host "FAIL The sample is missing: $([IO.Path]::GetRelativePath($repository, $required)) doesn't exist."
        exit 1
    }
}
if (-not $BrowserImage) {
    Write-Host 'ERROR -BrowserImage is empty: build the portal check image from portal/Containerfile.test, as portal/README.md describes, and name it.'
    exit 2
}
if (-not $SampleImage) {
    Write-Host 'ERROR -SampleImage is empty: build the sample image from samples/contoso-dotnet/.devcontainer/Containerfile, as this test''s README.md describes, and name it.'
    exit 2
}

$parent = [IO.Directory]::CreateDirectory($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)).FullName
$privateDirectory = (New-Item -ItemType Directory -Path (Join-Path $parent $pod)).FullName
if (-not $IsWindows) {
    & chmod 0700 $privateDirectory
    if ($LASTEXITCODE -ne 0) { throw "Could not make $privateDirectory private." }
}
$OutputDirectory = (New-Item -ItemType Directory -Path (Join-Path $privateDirectory 'receipts')).FullName
if (-not $IsWindows) {
    # The mapped non-root users reach only the bind mount, not its private host parent.
    & chmod 0777 $OutputDirectory
    if ($LASTEXITCODE -ne 0) { throw "Could not make $OutputDirectory writable to the workloads." }
}

function Invoke-Podman {
    & podman @args
    if ($LASTEXITCODE -ne 0) {
        throw "podman $($args[0]) failed with exit code $LASTEXITCODE"
    }
}

# podman image exists exits with status 0 when the image is on this machine and 1 when it isn't.
# Any other status, such as 125 when the engine's connection drops, answers neither, so the run
# asks again before it gives up.
function Test-Image([string] $image) {
    foreach ($attempt in 1..3) {
        $answer = (& podman image exists $image 2>&1) -join ' '
        if ($LASTEXITCODE -in 0, 1) {
            return $LASTEXITCODE -eq 0
        }
        Start-Sleep -Seconds 5
    }
    throw "Podman didn't say whether the image $image is on this machine (exit code $LASTEXITCODE): $answer"
}

# The exit status that a container wrote to a file, or $null before it writes one.
function Read-ExitStatus([string] $path) {
    $text = "$(Get-Content -Raw -LiteralPath $path -ErrorAction SilentlyContinue)".Trim()
    if ($text -match '^\d+$') { [int] $text } else { $null }
}

# --rm removes each container and its log when it stops, so each container writes its output and
# exit status to the output directory.
$common = @('--rm', '--init', '--pull=never', '--pod', $pod, '--label', $label, '--volume', "${OutputDirectory}:/run/sample")
$sampleLog = Join-Path $OutputDirectory 'sample.log'
$browserLog = Join-Path $OutputDirectory 'browser.log'
$appExit = Join-Path $OutputDirectory 'app-exit'
$browserExit = Join-Path $OutputDirectory 'browser-exit'
Write-Host "Run $runId uses the pod $pod"
# A failure is an ERROR, status 2, unless the run sets status 1 for a FAIL first.
$status = 2
$podRemoved = $true
$volumeCreated = $false
$rootVolume = "$pod-root"
$sampleMount = @()
$browserMount = @()
try {
    if (-not (Test-Image $BrowserImage)) {
        throw "The browser image $BrowserImage isn't on this machine; build it from portal/Containerfile.test first."
    }
    if (-not (Test-Image $SampleImage)) {
        throw "The sample image $SampleImage isn't on this machine; build it from samples/contoso-dotnet/.devcontainer/Containerfile first."
    }
    Write-Host "Setup: the sample image is $SampleImage"
    $watch = [Diagnostics.Stopwatch]::StartNew()

    if ($TrustBrowserProfile) {
        Invoke-Podman volume create --label $label $rootVolume | Out-Null
        $volumeCreated = $true
        $sampleMount = @('--volume', "${rootVolume}:/run/contoso-root:U")
        $browserMount = @('--volume', "${rootVolume}:/run/contoso-root:ro",
            '--env', 'CONTOSO_PROFILE_TRUST=1')
    }

    $podRemoved = $false
    Invoke-Podman pod create --name $pod --label $label --network none --shm-size 512m | Out-Null
    Invoke-Podman run --detach --name "$pod-app" @common @sampleMount --volume "${sample}:/sample:ro" $SampleImage `
        bash -c '{ cp -R /sample "$HOME/contoso-dotnet" && "$HOME/contoso-dotnet/run.sh"; } 2>&1 | tee /run/sample/sample.log; status=${PIPESTATUS[0]}; echo $status >/run/sample/app-exit; exit $status' | Out-Null

    $deadline = (Get-Date).AddMinutes(10)
    while ($true) {
        $output = "$(Get-Content -Raw -LiteralPath $sampleLog -ErrorAction SilentlyContinue)"
        if ($output -match 'Contoso Expenses is ready') {
            break
        }
        $stopped = Read-ExitStatus $appExit
        if ($null -eq $stopped) {
            # podman container exists exits with status 1 once the container is gone. Any other
            # status, as when the engine's connection drops under load, says nothing about the
            # container, so the run waits on and, if that's still Podman's answer at the
            # deadline, reports an ERROR.
            & podman container exists "$pod-app" 2>$null
            $answer = $LASTEXITCODE
            if ($answer -eq 1) {
                $stopped = Read-ExitStatus $appExit
                if ($null -eq $stopped) {
                    throw "The sample container is gone and recorded no exit status; see $sampleLog"
                }
            }
        }
        if ($null -ne $stopped) {
            $status = 1
            throw "The sample stopped before it was ready, with exit status $stopped; see $sampleLog"
        }
        if ((Get-Date) -gt $deadline) {
            if ($answer -ne 0) {
                throw "Podman didn't say whether the sample container is running (exit code $answer); see $sampleLog"
            }
            $status = 1
            throw "The sample wasn't ready within 10 minutes; see $sampleLog"
        }
        Start-Sleep -Seconds 2
    }

    $password = [regex]::Match($output, 'with the password (\S+)').Groups[1].Value
    if (-not $password) {
        $status = 1
        throw "The sample's output has no sign-in password; see $sampleLog"
    }
    if ($TrustBrowserProfile) {
        Invoke-Podman exec "$pod-app" sh -ec '
            umask 077
            pem=/run/contoso-root/root-ca.crt
            if ! azure-double certificate export >"$pem" 2>/dev/null; then
                echo "Could not export the sample public root certificate." >&2
                exit 1
            fi
            if [ ! -s "$pem" ]; then
                echo "The sample public root certificate export is missing or empty." >&2
                exit 1
            fi'
    }
    Write-Host 'Running the browser checks'
    & podman run --user dev --name "$pod-browser" @common @browserMount --volume "${PSScriptRoot}/browser:/run/browser:ro" `
        --env "SIGN_IN_PASSWORD=$password" `
        $BrowserImage sh -c 'node /run/browser/checks.mjs; status=$?; echo $status >/run/sample/browser-exit; exit $status' 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $browserLog | Write-Host
    $podmanStatus = $LASTEXITCODE
    $checked = Read-ExitStatus $browserExit
    if ($null -eq $checked) {
        throw "The browser checks recorded no exit status, and podman run exited with code $podmanStatus; see $browserLog"
    }
    if ($checked -ne $podmanStatus) {
        Write-Host "podman run exited with code $podmanStatus; the result uses the browser checks' recorded status, $checked."
    }
    if ($checked -ne 0) {
        $status = 1
        throw 'The browser checks failed.'
    }
    $status = 0
} catch {
    $reason = $_.Exception.Message
} finally {
    # Removes only this run's pod, with its containers, by its exact name. podman pod exists exits
    # with status 1 once the pod is gone.
    for ($attempt = 1; -not $podRemoved -and $attempt -le 3; $attempt++) {
        & podman pod rm --force $pod 2>&1 | Out-Null
        & podman pod exists $pod 2>$null
        $podRemoved = $LASTEXITCODE -eq 1
        if (-not $podRemoved) {
            Start-Sleep -Seconds 5
        }
    }
    if ($volumeCreated) {
        & podman volume rm $rootVolume 2>&1 | Out-Null
        if ($LASTEXITCODE -eq 0) {
            Write-Host "Removed the public certificate volume $rootVolume."
        } else {
            Write-Host "ERROR Podman didn't remove the public certificate volume $rootVolume. After removing the pod, run: podman volume rm $rootVolume"
            if ($status -eq 0) {
                $status = 2
                $reason = 'The browser checks passed, but the run left its public certificate volume.'
            }
        }
    }
}

if (Test-Path variable:watch) {
    Write-Host "The run took $([int] $watch.Elapsed.TotalSeconds) s after setup."
}
Write-Host "Results: $OutputDirectory"
if (-not $podRemoved) {
    Write-Host "ERROR Podman didn't confirm that the pod $pod is gone. Remove it with: podman pod rm --force $pod"
    if ($status -eq 0) {
        $status = 2
        $reason = 'The browser checks passed, but the run left its pod.'
    }
}
if ($status -eq 0) {
    Write-Host 'The sample signed both users in through Azure Double and showed their accounts, and signing out ended the session.'
} else {
    Write-Host "$(if ($status -eq 1) { 'FAIL' } else { 'ERROR' }) $reason"
}
exit $status
