$ErrorActionPreference = 'Stop'
$checker = Join-Path $PSScriptRoot '../scripts/check-changelog.ps1'
$repo = Join-Path ([IO.Path]::GetTempPath()) "double-changelog-$([guid]::NewGuid())"
$pass = 'Changelog entries under Unreleased pass the contributor review check.'
$missing = 'Add a new changelog entry under ## [Unreleased].'
$missing42 = 'Add a new changelog entry for pull request #42 under ## [Unreleased].'
$passed = 0
$failed = 0

function Invoke-Git {
  $result = & git @args
  if ($LASTEXITCODE -ne 0) {
    throw "git $($args -join ' ') exited with $LASTEXITCODE."
  }
  $result
}

function Add-Change {
  param([string]$Path, [string]$Content, [string]$Message)

  Set-Content -LiteralPath $Path -Value $Content -Encoding utf8NoBOM
  Invoke-Git add -- $Path
  Invoke-Git commit --quiet -m $Message
  Invoke-Git rev-parse HEAD
}

function Assert-Check {
  param([string]$Name, [int]$ExitCode, [string]$Output, [string[]]$Arguments)

  $actual = (& pwsh -NoProfile -File $checker @Arguments 2>&1) -join "`n"
  $actualExit = $LASTEXITCODE
  if ($actualExit -eq $ExitCode -and $actual -ceq $Output) {
    $script:passed++
    Write-Output "PASS ${Name}: exit $actualExit; $actual"
  } else {
    $script:failed++
    Write-Output "FAIL ${Name}: expected exit $ExitCode; $Output"
    Write-Output "  observed exit $actualExit; $actual"
  }
}

New-Item -ItemType Directory -Path $repo | Out-Null
Push-Location -LiteralPath $repo
try {
  Invoke-Git init --quiet --initial-branch=base --template=
  Invoke-Git config user.name 'Fixture Contributor'
  Invoke-Git config user.email 'fixture@example.invalid'
  Invoke-Git config commit.gpgsign false
  Invoke-Git config core.hooksPath .git/no-hooks

  $entry41 = '- Add offline help. ([#41](https://github.com/Azure/double/pull/41) by [@sample-user](https://github.com/sample-user))'
  $entry42 = '- Show command examples in help. ([#42](https://github.com/Azure/double/pull/42) by [@sample-user](https://github.com/sample-user))'
  $original = "# Changelog`n`nChanges by release.`n`n## [Unreleased]`n`n### Added`n`n$entry41"
  $start = Add-Change CHANGELOG.md $original 'Start the changelog'
  Assert-Check 'root commit with valid entry' 0 $pass @('-Commit', $start)
  $null = Add-Change README.md '# Azure Double' 'Add the readme'
  Invoke-Git switch --quiet -c contribution
  $prose = $original.Replace('Changes by release.', 'Notable changes by release.')
  $proseOnly = Add-Change CHANGELOG.md $prose 'Clarify the changelog introduction'
  $null = Add-Change help.txt 'Help now includes examples.' 'Document command examples in help'
  $wrong = Add-Change CHANGELOG.md "$prose`n$($entry42.Replace('42', '43'))" 'Record a different change'
  $missingLink = Add-Change CHANGELOG.md "$prose`n- Show command examples in help." 'Draft the release note'
  $released = Add-Change CHANGELOG.md "$prose`n`n## [0.1.0]`n`n$entry42" 'Add the entry to a release'
  $edited = Add-Change CHANGELOG.md ($prose.Replace('Add offline help.', 'Add help that works offline.')) 'Clarify an existing entry'
  $duplicate = Add-Change CHANGELOG.md "$prose`n$entry41" 'Repeat an existing entry'
  $newEntry = Add-Change CHANGELOG.md "$prose`n$entry42" 'Record command examples under Unreleased'
  $head = Add-Change help.txt 'Help now includes runnable examples.' 'Refine command examples'

  Invoke-Git switch --quiet base
  $base = Add-Change CHANGELOG.md "$original`n$($entry42.Replace('42', '44'))" 'Update changelog on the base branch'
  $docs = Add-Change CONTRIBUTING.md '# Contributing' 'Add contributor guidance'

  Assert-Check 'PR range rejects prose-only edit' 1 $missing @('-Base', $base, '-Commit', $proseOnly)
  Assert-Check 'PR range rejects an unrelated PR number' 1 $missing42 @('-Base', $base, '-Commit', $wrong, '-PullRequestNumber', '42')
  Assert-Check 'PR range rejects an entry under a release' 1 $missing @('-Base', $base, '-Commit', $released)
  Assert-Check 'PR range rejects edits to an existing entry' 1 $missing @('-Base', $base, '-Commit', $edited)
  Assert-Check 'PR range rejects a duplicate entry' 1 $missing @('-Base', $base, '-Commit', $duplicate)
  Assert-Check 'PR range accepts a new entry for the PR across commits' 0 $pass @('-Base', $base, '-Commit', $head, '-PullRequestNumber', '42')
  Assert-Check 'local range accepts a new entry without an expected PR number' 0 $pass @('-Base', $base, '-Commit', $head)
  Assert-Check 'commit-only mode accepts a prose edit' 0 $pass @('-Commit', $proseOnly)
  Assert-Check 'commit-only mode still checks entry format' 1 "line 10: the entry has no matching Azure/double pull request link`nline 10: the entry has no matching contributor link" @('-Commit', $missingLink)
  Assert-Check 'commit-only mode skips a commit with no changelog change' 0 'CHANGELOG.md does not change in this commit; check skipped.' @('-Commit', $head)
  $docsSkip = "CHANGELOG.md does not change from merge base $base to commit $docs; check skipped."
  Assert-Check 'PR range skips contributor guidance with no changelog change' 0 $docsSkip @('-Base', $base, '-Commit', $docs)
} finally {
  Pop-Location
  Remove-Item -LiteralPath $repo -Recurse -Force
}

Write-Output "$passed of $($passed + $failed) changelog checker tests passed."
if ($failed) {
  exit 1
}
