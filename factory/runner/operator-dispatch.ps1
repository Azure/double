<#
.SYNOPSIS
Adds operator rules and the step's earlier repair tasks to a work order's prompt, then hands
the order to copilot-dispatch.

.DESCRIPTION
`runner run` starts this script with a work order as its last argument:

    runner run ... -- pwsh -NoProfile -File factory/runner/operator-dispatch.ps1 -Config FILE

The work order's prompt holds only the step's template. This script writes a copy of the
order beside it, `order.operator.json`, whose prompt, `prompt.operator.md`, is the template
followed by the operator's rules and by the step's repair tasks recorded on the order's current
input versions, so a repeated attempt learns why the last one failed. A prompt too long for one
command-line argument goes to `prompt.full.md`, and the prompt passed names that file. It then runs copilot-dispatch on the
copy, so Copilot's usage report and logs stay beside the work order, and exits with
copilot-dispatch's status. The runner reads the spending copilot-dispatch reports.

The configuration file is JSON:

    {
      "rules": "path of a Markdown file with the operator's rules",
      "dispatch": ["copilot-dispatch arguments, such as --credits-per-unit 10 or --allow-all"],
      "models": { "default": "optional model for every agent", "Rowan": "optional model for one agent" },
      "repair": { "default": "optional model for repair attempts", "Rowan": "optional model for one agent" },
      "status": "optional path of a file that receives one line per dispatch",
      "program": "optional path of copilot-dispatch when it is not on PATH"
    }

When `models` names a model for the order's agent, or a `default`, this script drops any
`--model` from `dispatch` and passes that model instead, so implementation agents can run on a
cheaper model than review agents. Each status line names the step's agent and model.

A repair attempt is an order whose attempt is above 1, or one that follows a failed result in
the run record. When `repair` names a model for it, that model replaces the `models` choice,
and the status file gets a line naming both models and the failing check output behind the
switch.
#>
param(
    [Parameter(Mandatory)][string]$Config,
    [Parameter(Mandatory, Position = 0)][string]$Order
)
$ErrorActionPreference = 'Stop'

function Add-Status([string]$Path, [string]$Line) {
    if ($Path) {
        $stamp = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
        Add-Content -LiteralPath $Path -Value "- $stamp $Line"
    }
}

$settings = Get-Content -LiteralPath $Config -Raw | ConvertFrom-Json
$work = Get-Content -LiteralPath $Order -Raw | ConvertFrom-Json
$dir = Split-Path -LiteralPath $Order
$forward = $Order

if ($work.prompt -and -not $work.workflow) {
    $text = (Get-Content -LiteralPath $work.prompt -Raw).TrimEnd()
    $text += "`n`n## Operator rules for this run`n`n" + (Get-Content -LiteralPath $settings.rules -Raw).Trim()

    # The order's output is runs/<run>/dispatch/<step>/<n>/output.json under the state directory.
    $run = Split-Path (Split-Path (Split-Path (Split-Path -LiteralPath $work.output)))
    $latest = Get-ChildItem -LiteralPath (Join-Path $run 'record') -File |
        Where-Object { $_.Name -match '^\d+\.json$' } |
        Sort-Object { [long]$_.BaseName } |
        Select-Object -Last 1
    if ($latest) {
        $record = Get-Content -LiteralPath $latest.FullName -Raw | ConvertFrom-Json
        # Only repair tasks that read the order's current version of each input they share with it
        # are this attempt's history; a task recorded on an earlier version of an input was settled
        # by that version's supply. A task whose dispatch program couldn't start an agent says
        # nothing about the work, so it isn't shown either.
        $current = @{}
        foreach ($name in $work.inputs.PSObject.Properties.Name) {
            $current[$name] = ("$($work.inputs.$name)" -replace '\\', '/')
        }
        $repairs = @($record.repairs | Where-Object {
                ($_.step -eq $work.step -or $_.role -eq $work.agent) -and
                "$($_.actual)" -notmatch 'copilot-dispatch: cannot start' -and
                -not @($_.inputs.PSObject.Properties | Where-Object {
                        $current.ContainsKey($_.Name) -and
                        -not $current[$_.Name].EndsWith(("$($_.Value)" -replace '\\', '/'))
                    })
            })
        if ($repairs.Count -gt 0) {
            $text += "`n`n## Earlier attempts failed their checks`n`nFix what each repair task names before you return a result. Paths are relative to the factory state directory, two levels above the run directory.`n"
            foreach ($repair in $repairs) {
                $text += "`n### Step ``$($repair.step)``, attempt $($repair.attempt)`n`n- Expected: $($repair.expected)`n- Artifacts: $(@($repair.artifacts) -join ', ')`n- Actual:`n`n``````text`n$($repair.actual)`n```````n"
            }
        }
    }

    $prompt = Join-Path $dir 'prompt.operator.md'
    # copilot-dispatch passes the prompt as one command-line argument, and a Windows command line
    # holds at most 32767 characters. A longer prompt goes to prompt.full.md, and the prompt that
    # is passed names that file.
    if ($text.Length -gt 28000) {
        $full = Join-Path $dir 'prompt.full.md'
        Set-Content -LiteralPath $full -Value $text -NoNewline -Encoding utf8
        $text = "Your complete instructions for this step are in the file ``$full``. Read that whole file before you do anything else, then follow it exactly; it is the prompt for this step."
    }
    Set-Content -LiteralPath $prompt -Value $text -NoNewline -Encoding utf8
    $work.prompt = $prompt
    $forward = Join-Path $dir 'order.operator.json'
    Set-Content -LiteralPath $forward -Value ($work | ConvertTo-Json -Depth 8) -Encoding utf8
}

$dispatch = @($settings.dispatch)
$model = $null
if ($settings.models) {
    $model = $settings.models.($work.agent)
    if (-not $model) { $model = $settings.models.default }
}
# A repair attempt follows a failed check: an earlier attempt of the same step, or a later step
# whose failure sent the run back here. It runs on the `repair` model, not the first-attempt one.
$failed = $null
if ($record -and $record.results) {
    $last = @($record.results)[-1]
    if ($last -and -not $last.passed) { $failed = $last }
}
if ($settings.repair -and ($work.attempt -gt 1 -or $failed)) {
    $stronger = $settings.repair.($work.agent)
    if (-not $stronger) { $stronger = $settings.repair.default }
    if ($stronger -and $stronger -ne $model) {
        $why = "attempt $($work.attempt) repeats the step"
        $trigger = ''
        if ($failed) {
            $why = "step $($failed.step), attempt $($failed.attempt), failed its check"
            $task = @($record.repairs | Where-Object { $_.step -eq $failed.step -and $_.attempt -eq $failed.attempt }) |
                Select-Object -Last 1
            if ($task) {
                $actual = ("$($task.actual)" -replace '\s+', ' ').Trim()
                if ($actual.Length -gt 400) { $actual = $actual.Substring(0, 400) + '...' }
                $trigger = "; failing check output: $actual (artifacts: $(@($task.artifacts) -join ', '); record: $($latest.Name))"
            }
        }
        $first = if ($model) { $model } else { 'the dispatch default' }
        Add-Status $settings.status "repair escalation for step $($work.step), attempt $($work.attempt), agent $($work.agent): model $stronger instead of $first, because $why$trigger"
        $model = $stronger
    }
}
if ($model) {
    $kept = @()
    for ($i = 0; $i -lt $dispatch.Count; $i++) {
        if ($dispatch[$i] -eq '--model') { $i++ } else { $kept += $dispatch[$i] }
    }
    $dispatch = $kept + @('--model', $model)
} else {
    $at = [array]::IndexOf($dispatch, '--model')
    $model = if ($at -ge 0 -and $at + 1 -lt $dispatch.Count) { $dispatch[$at + 1] } else { "Copilot's default" }
}

Add-Status $settings.status "dispatching step $($work.step), attempt $($work.attempt), agent $($work.agent), model $model, reserved $($work.reserved)"

# The runner reuses a step's passing result whenever its inputs are unchanged, even when a later
# step's failure sent the run back to it for a repair. The evaluator is then dispatched again on
# the build it already failed, and the builder never sees the repair tasks. Refuse that dispatch
# before it spends anything; the runner records the refusal as this attempt's failure.
$moves = @($record.transitions)
$reusedAfterFailure = $moves.Count -ge 2 -and
    $moves[-1].from -eq 'build-the-fake' -and $moves[-1].to -eq $work.step -and $moves[-1].reused -and
    $moves[-2].from -eq $work.step -and $moves[-2].to -eq 'build-the-fake' -and -not $moves[-2].passed
if ($work.step -eq 'check-and-repair' -and $reusedAfterFailure) {
    $build = "$($work.inputs.'build-the-fake')" -replace '\\', '/'
    $failedBefore = @($record.results | Where-Object {
            $_.step -eq $work.step -and -not $_.passed -and $_.next -eq 'build-the-fake' -and
            $build.EndsWith("$($_.inputs.'build-the-fake')")
        })
    if ($failedBefore.Count -gt 0) {
        $earlier = $failedBefore[-1]
        $why = "operator refused to dispatch step $($work.step), attempt $($work.attempt): its build input $($earlier.inputs.'build-the-fake') already failed step $($earlier.step), attempt $($earlier.attempt), whose failure sent the run to build-the-fake, but the runner reused that build instead of running a repair. No new build exists, so a new evaluation cannot change the result. The repair tasks from attempt $($earlier.attempt) stand."
        Add-Status $settings.status $why
        [Console]::Error.WriteLine($why)
        Write-Output '{"spent": 0}'
        exit 4
    }
}

# The operator can pause new dispatches, for example while the container host restarts, by
# creating HOLD next to the status file. The order waits without starting a container or spending
# anything, then proceeds once the operator removes HOLD.
$hold = Join-Path (Split-Path -Parent $settings.status) 'HOLD'
if (Test-Path -LiteralPath $hold) {
    Add-Status $settings.status "holding step $($work.step), attempt $($work.attempt): $hold exists, so no container starts until the operator removes it"
    while (Test-Path -LiteralPath $hold) { Start-Sleep -Seconds 15 }
    Add-Status $settings.status "released hold on step $($work.step), attempt $($work.attempt)"
}

$program = if ($settings.program) { $settings.program } else { 'copilot-dispatch' }
if (-not (Get-Command -Name $program -CommandType Application -ErrorAction SilentlyContinue)) {
    $why = "operator could not start step $($work.step), attempt $($work.attempt): the dispatch program '$program' is not a file or on PATH; set ""program"" in $Config to its path"
    Add-Status $settings.status $why
    [Console]::Error.WriteLine($why)
    Write-Output '{"spent": 0}'
    exit 5
}
$arguments = $dispatch + @($forward)
& $program @arguments
$code = $LASTEXITCODE
Add-Status $settings.status "step $($work.step), attempt $($work.attempt), agent $($work.agent), model ${model}: the agent finished with exit status $code; the runner checks its output next"
exit $code
