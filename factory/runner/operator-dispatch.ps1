<#
.SYNOPSIS
Adds operator rules and the step's earlier repair tasks to a work order's prompt, then hands
the order to copilot-dispatch.

.DESCRIPTION
`runner run` starts this script with a work order as its last argument:

    runner run ... -- pwsh -NoProfile -File factory/runner/operator-dispatch.ps1 -Config FILE

The work order's prompt holds only the step's template. This script writes a copy of the
order beside it, `order.operator.json`, whose prompt, `prompt.operator.md`, is the template
followed by the operator's rules and by every repair task the run record holds for the step,
so a repeated attempt learns why the last one failed. It then runs copilot-dispatch on the
copy, so Copilot's usage report and logs stay beside the work order, and exits with
copilot-dispatch's status. The runner reads the spending copilot-dispatch reports.

The configuration file is JSON:

    {
      "rules": "path of a Markdown file with the operator's rules",
      "dispatch": ["copilot-dispatch arguments, such as --credits-per-unit 10 or --allow-all"],
      "models": { "default": "optional model for every agent", "Rowan": "optional model for one agent" },
      "status": "optional path of a file that receives one line per dispatch"
    }

When `models` names a model for the order's agent, or a `default`, this script drops any
`--model` from `dispatch` and passes that model instead, so implementation agents can run on a
cheaper model than review agents. Each status line names the step's agent and model.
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
        $repairs = @($record.repairs | Where-Object { $_.step -eq $work.step -or $_.role -eq $work.agent })
        if ($repairs.Count -gt 0) {
            $text += "`n`n## Earlier attempts failed their checks`n`nFix what each repair task names before you return a result. Paths are relative to the factory state directory, two levels above the run directory.`n"
            foreach ($repair in $repairs) {
                $text += "`n### Step ``$($repair.step)``, attempt $($repair.attempt)`n`n- Expected: $($repair.expected)`n- Artifacts: $(@($repair.artifacts) -join ', ')`n- Actual:`n`n``````text`n$($repair.actual)`n```````n"
            }
        }
    }

    $prompt = Join-Path $dir 'prompt.operator.md'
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
$arguments = $dispatch + @($forward)
& copilot-dispatch @arguments
$code = $LASTEXITCODE
Add-Status $settings.status "step $($work.step), attempt $($work.attempt), agent $($work.agent), model ${model}: the agent finished with exit status $code; the runner checks its output next"
exit $code
