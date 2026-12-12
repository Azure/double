$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$default = New-Item -ItemType Directory -Path "$HOME/.copilot"
$marker = New-Item -ItemType File -Path "$default/untouched" -Value 'unchanged'
$digest = (Get-FileHash $marker).Hash
if (Test-Path -LiteralPath $env:COPILOT_HOME) { throw 'Expected a fresh Copilot home.' }
copilot version
$before = copilot plugin list --json | ConvertFrom-Json -NoEnumerate
if ($before -isnot [array] -or @($before | Where-Object source -CNE 'builtin').Count) {
  throw 'Found a non-built-in plugin before installation.'
}

$commands = @('copilot plugin marketplace add .', 'copilot plugin install azure-double@azure-double', 'copilot plugin list --json')
if ($env:DOCUMENTED -eq '1') {
  $readme = Get-Content -Raw -LiteralPath factory/README.md
  $block = [regex]::Match($readme, '(?ms)^```powershell\r?\n(?<commands>.*?)\r?\n```[ \t]*\r?$')
  if (-not $block.Success) { throw 'No PowerShell install example in factory/README.md.' }
  $commands = $block.Groups['commands'].Value -split '\r?\n'
}

foreach ($line in $commands) {
  if ($line -cnotmatch '^copilot (plugin (marketplace add \S+|install [a-z0-9.@-]+|list --json))$') {
    throw "Not a plugin installation command: $line"
  }
  $arguments = $Matches[1] -split ' '
  $output = & copilot @arguments
  if ($arguments[1] -eq 'list') { $listing = $output | ConvertFrom-Json -NoEnumerate } else { $output }
}

$manifest = Get-Content -Raw factory/plugin.json | ConvertFrom-Json
$catalog = Get-Content -Raw .github/plugin/marketplace.json | ConvertFrom-Json
$entry = @($catalog.plugins | Where-Object name -CEQ $manifest.name)
if ($entry.Count -ne 1 -or $entry[0].source -cne './factory') { throw 'Wrong marketplace source.' }
if ($entry[0].PSObject.Properties['version']) { throw 'The plugin manifest sets the version, not the marketplace.' }
$builtins = @($listing | Where-Object source -CEQ 'builtin' | Sort-Object name)
if ((ConvertTo-Json -InputObject $builtins -Compress) -cne (ConvertTo-Json -InputObject @($before | Sort-Object name) -Compress)) {
  throw 'Installation changed the built-in plugins.'
}
$installed = @($listing | Where-Object source -CNE 'builtin')
if ($listing -isnot [array] -or $installed.Count -ne 1) { throw 'Expected one installed plugin.' }
$plugin = $installed[0]
if ($plugin.name -cne $manifest.name -or !$manifest.version -or $plugin.version -cne $manifest.version -or
    !$plugin.enabled -or $plugin.source -cne 'live' -or $plugin.marketplace -cne $catalog.name -or
    $plugin.installedFrom -cne $PWD.Path -or $plugin.rootPath -cne (Join-Path $PWD 'factory')) {
  throw "Unexpected installed plugin: $($plugin | ConvertTo-Json -Compress)"
}
$plugin | ConvertTo-Json -Compress
if (@(Get-ChildItem -Force $default).Count -ne 1 -or (Get-FileHash $marker).Hash -ne $digest) {
  throw 'Installation changed the default Copilot home.'
}
