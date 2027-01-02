#!/usr/bin/env pwsh
<#
.SYNOPSIS
Exports Azure's built-in role definitions to a JSON file that holds no account details.

.DESCRIPTION
Lists the role definitions at tenant scope with one or more GET requests and changes nothing in
Azure. It signs in with the Azure CLI in a temporary configuration folder, so it neither uses nor
changes your own sign-in, and removes the folder when it ends.

It keeps a role only when its type is BuiltInRole, its name is a GUID, no assignable scope names a
subscription or a resource group, and no account created it. It writes nothing when the result
still holds the signed-in subscription or tenant ID, a subscription, resource group or management
group path, or an email address.

.PARAMETER OutputFile
The file to write. The script refuses to replace an existing file.

.PARAMETER InputFile
A saved answer of the same request, to check and clean without calling Azure.

.PARAMETER ExportedOn
The UTC date of the saved answer, as yyyy-MM-dd. Required with -InputFile.

.PARAMETER Forbidden
More values that the result must not hold, such as the subscription and tenant ID of a saved answer.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $OutputFile,
    [string] $InputFile,
    [string] $ExportedOn,
    [string[]] $Forbidden = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$apiVersion = '2022-05-01-preview'
$guid = '^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$'

function Read-Json([string] $Text) {
    # -DateKind String keeps the timestamps as Azure wrote them.
    $Text | ConvertFrom-Json -AsHashtable -Depth 100 -DateKind String
}

function Invoke-Az([string[]] $Arguments) {
    $output = & az @Arguments
    if ($LASTEXITCODE -ne 0) { throw "az $($Arguments[0]) failed with exit code $LASTEXITCODE." }
    $output -join "`n"
}

function Get-RolesFromAzure {
    $folder = Join-Path ([IO.Path]::GetTempPath()) "built-in-roles-$([guid]::NewGuid())"
    $previous = $env:AZURE_CONFIG_DIR
    New-Item -ItemType Directory -Path $folder | Out-Null
    try {
        $env:AZURE_CONFIG_DIR = $folder
        Invoke-Az @('login', '--output', 'none') | Out-Null
        $account = Read-Json (Invoke-Az @('account', 'show', '--output', 'json'))
        $script:Forbidden += @($account['id'], $account['tenantId'])
        $url = 'https://management.azure.com/providers/Microsoft.Authorization/roleDefinitions' +
            "?api-version=$apiVersion&`$filter=type%20eq%20'BuiltInRole'"
        while ($url) {
            $page = Read-Json (Invoke-Az @('rest', '--method', 'get', '--url', $url, '--output', 'json'))
            $page['value']
            $url = $page['nextLink']
        }
    }
    finally {
        $env:AZURE_CONFIG_DIR = $previous
        Remove-Item -Recurse -Force $folder
    }
}

function Test-Kept($Role) {
    $properties = $Role['properties']
    if ($properties['type'] -cne 'BuiltInRole') { return $false }
    if ($Role['name'] -notmatch $guid) { return $false }
    if ($properties['createdBy']) { return $false }
    foreach ($scope in $properties['assignableScopes']) {
        if ($scope -match '/(subscriptions|resourceGroups)(/|$)') { return $false }
    }
    $true
}

if (Test-Path $OutputFile) { throw "$OutputFile exists. Name a new file." }
if ($InputFile) {
    if ($ExportedOn -notmatch '^\d{4}-\d{2}-\d{2}$') {
        throw '-InputFile needs -ExportedOn, the UTC date of the saved answer, as yyyy-MM-dd.'
    }
    $answer = Read-Json (Get-Content -Raw $InputFile)
    if ($answer['nextLink']) { throw "$InputFile holds one page of several. Save every page's roles in one file." }
    $roles = @($answer['value'])
}
else {
    if ($ExportedOn) { throw '-ExportedOn goes with -InputFile.' }
    $ExportedOn = [DateTime]::UtcNow.ToString('yyyy-MM-dd')
    $roles = @(Get-RolesFromAzure)
}

$kept = @($roles | Where-Object { Test-Kept $_ } | Sort-Object { $_['name'] } | ForEach-Object {
        $properties = $_['properties']
        [ordered]@{
            name             = $_['name']
            roleName         = $properties['roleName']
            type             = $properties['type']
            description      = $properties['description']
            assignableScopes = @($properties['assignableScopes'])
            permissions      = @($properties['permissions'])
            createdOn        = $properties['createdOn']
            updatedOn        = $properties['updatedOn']
        }
    })
if ($kept.Count -eq 0) { throw 'The answer holds no built-in role.' }

$text = [ordered]@{ exportedOn = $ExportedOn; apiVersion = $apiVersion; roles = $kept } |
    ConvertTo-Json -Depth 100
foreach ($value in $Forbidden) {
    if ($value -and $text.Contains($value, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'The result holds the ID of the subscription or tenant it came from, so nothing was written.'
    }
}
# Role actions such as Microsoft.Management/managementGroups/read aren't paths: a path starts with a slash.
if ($text -match '"/(subscriptions|resourceGroups|providers/Microsoft\.Management/managementGroups)(/|")') {
    throw 'The result holds a subscription, resource group or management group path, so nothing was written.'
}
if ($text -match '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+') {
    throw 'The result holds an email address, so nothing was written.'
}

[IO.File]::WriteAllText(
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputFile), $text + "`n")
Write-Host "Kept $($kept.Count) of $($roles.Count) roles in $OutputFile."
