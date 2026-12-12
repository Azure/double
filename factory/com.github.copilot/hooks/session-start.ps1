$null = [Console]::In.ReadToEnd()
$table = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'routing.md'))
@{ additionalContext = $table } | ConvertTo-Json -Compress
