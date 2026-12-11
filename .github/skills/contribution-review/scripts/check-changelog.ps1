param(
  [string]$Commit = 'HEAD',
  [string]$Base
)

$ErrorActionPreference = 'Stop'
$root = git rev-parse --show-toplevel
if ($LASTEXITCODE -ne 0) {
  throw 'Cannot find a Git repository in the current directory.'
}

$revision = git -C $root rev-parse --verify --end-of-options "${Commit}^{commit}"
if ($LASTEXITCODE -ne 0) {
  throw "Cannot resolve commit: $Commit"
}

if ($Base) {
  $baseRevision = git -C $root rev-parse --verify --end-of-options "${Base}^{commit}"
  if ($LASTEXITCODE -ne 0) {
    throw "Cannot resolve base commit: $Base"
  }
  $mergeBase = git -C $root merge-base $baseRevision $revision
  if ($LASTEXITCODE -ne 0) {
    throw "Commits $baseRevision and $revision have no common ancestor."
  }
  $changed = @(git -C $root diff --name-only $mergeBase $revision -- CHANGELOG.md)
  $scope = "from merge base $mergeBase to commit $revision"
} else {
  $parents = git -C $root rev-list --parents -n 1 $revision
  if ($LASTEXITCODE -ne 0) {
    throw "Cannot inspect parents of commit $revision."
  }
  $parents = $parents -split ' '
  if ($parents.Count -gt 1) {
    $changed = @(git -C $root diff --name-only $parents[1] $revision -- CHANGELOG.md)
  } else {
    $changed = @(git -C $root diff-tree --root --no-commit-id --name-only -r $revision -- CHANGELOG.md)
  }
  $scope = 'in this commit'
}
if ($LASTEXITCODE -ne 0) {
  throw "Cannot list the changes $scope."
}
if ($changed.Count -eq 0) {
  Write-Output "CHANGELOG.md does not change $scope; check skipped."
  exit 0
}

$lines = @(git -C $root show "${revision}:CHANGELOG.md")
if ($LASTEXITCODE -ne 0) {
  throw "Cannot read CHANGELOG.md at commit $revision."
}

$foundUnreleased = $false
$findings = [System.Collections.Generic.List[string]]::new()
for ($i = 0; $i -lt $lines.Count; $i++) {
  $line = $lines[$i]
  if (-not $foundUnreleased) {
    if ($line -ceq '## [Unreleased]') {
      $foundUnreleased = $true
    }
    continue
  }
  if ($line.StartsWith('## ')) {
    break
  }
  if ($line -match '^\s*(?:[-*+]|\d+[.)])[ \t]+(.*)$') {
    $entry = $Matches[1]
    $number = $i + 1
    if ($entry -cmatch '^Merge (?:pull request |branch |remote-tracking branch |tag |commit )') {
      $findings.Add("line ${number}: the entry records a merge commit")
      continue
    }
    $hasPullRequest = $entry -cmatch '\[#(?<number>[0-9]+)\]\(https://github\.com/Azure/double/pull/\k<number>\)'
    $hasContributor = $entry -cmatch '\[@(?<handle>[A-Za-z0-9][A-Za-z0-9-]*)\]\(https://github\.com/\k<handle>\)'
    if (-not $hasPullRequest) {
      $findings.Add("line ${number}: the entry has no matching Azure/double pull request link")
    }
    if (-not $hasContributor) {
      $findings.Add("line ${number}: the entry has no matching contributor link")
    }
    if ($hasPullRequest -and $hasContributor -and $entry -cnotmatch '\(\[#(?<number>[0-9]+)\]\(https://github\.com/Azure/double/pull/\k<number>\) by \[@(?<handle>[A-Za-z0-9][A-Za-z0-9-]*)\]\(https://github\.com/\k<handle>\)\)\s*$') {
      $findings.Add("line ${number}: the entry must end with the pull request and contributor links")
    }
  }
}

if (-not $foundUnreleased) {
  $findings.Add('no ## [Unreleased] section')
}
if ($findings.Count -gt 0) {
  $findings | ForEach-Object { Write-Output $_ }
  exit 1
}
Write-Output 'Changelog entries under Unreleased pass the contributor review check.'
