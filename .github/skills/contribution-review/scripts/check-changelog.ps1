param(
  [string]$Commit = 'HEAD',
  [string]$Base,
  [ValidatePattern('^[1-9][0-9]*$')]
  [string]$PullRequestNumber
)

$ErrorActionPreference = 'Stop'
if ($PullRequestNumber -and -not $Base) {
  throw 'Use -Base when specifying -PullRequestNumber.'
}

function Read-Unreleased {
  param([string[]]$Lines)

  $found = $false
  $entries = [System.Collections.Generic.List[object]]::new()
  for ($i = 0; $i -lt $Lines.Count; $i++) {
    $line = $Lines[$i]
    if (-not $found) {
      $found = $line -ceq '## [Unreleased]'
      continue
    }
    if ($line.StartsWith('## ')) {
      break
    }
    if ($line -match '^\s*(?:[-*+]|\d+[.)])[ \t]+(.*)$') {
      $entries.Add([pscustomobject]@{ Text = $Matches[1]; Number = $i + 1 })
    }
  }
  [pscustomobject]@{ Found = $found; Entries = $entries }
}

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
  $changed = @(git -C $root diff --no-renames --name-status $mergeBase $revision -- CHANGELOG.md)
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

$pullRequestLink = '\[#(?<number>[0-9]+)\]\(https://github\.com/Azure/double/pull/\k<number>\)'
$contributorLink = '\[@(?<handle>[A-Za-z0-9][A-Za-z0-9-]*)\]\(https://github\.com/\k<handle>\)'
$credit = "\($pullRequestLink by $contributorLink\)\s*$"
$unreleased = Read-Unreleased $lines
$headNumbers = [System.Collections.Generic.HashSet[string]]::new()
$findings = [System.Collections.Generic.List[string]]::new()
foreach ($item in $unreleased.Entries) {
  $entry = $item.Text
  $number = $item.Number
  if ($entry -cmatch '^Merge (?:pull request |branch |remote-tracking branch |tag |commit )') {
    $findings.Add("line ${number}: the entry records a merge commit")
    continue
  }
  $hasPullRequest = $entry -cmatch $pullRequestLink
  $hasContributor = $entry -cmatch $contributorLink
  if (-not $hasPullRequest) {
    $findings.Add("line ${number}: the entry has no matching Azure/double pull request link")
  }
  if (-not $hasContributor) {
    $findings.Add("line ${number}: the entry has no matching contributor link")
  }
  if ($hasPullRequest -and $hasContributor) {
    if ($entry -cmatch $credit) {
      $null = $headNumbers.Add($Matches['number'])
    } else {
      $findings.Add("line ${number}: the entry must end with the pull request and contributor links")
    }
  }
}

if (-not $unreleased.Found) {
  $findings.Add('no ## [Unreleased] section')
}
if ($Base -and $findings.Count -eq 0) {
  # Compare credits by PR number so edits or copies of an existing entry do not count.
  if ($changed[0] -cnotmatch '^A\t') {
    $baseLines = @(git -C $root show "${mergeBase}:CHANGELOG.md")
    if ($LASTEXITCODE -ne 0) {
      throw "Cannot read CHANGELOG.md at merge base $mergeBase."
    }
    foreach ($item in (Read-Unreleased $baseLines).Entries) {
      if ($item.Text -cmatch $credit) {
        $null = $headNumbers.Remove($Matches['number'])
      }
    }
  }
  if ($PullRequestNumber) {
    if (-not $headNumbers.Contains($PullRequestNumber)) {
      $findings.Add("Add a new changelog entry for pull request #$PullRequestNumber under ## [Unreleased].")
    }
  } elseif ($headNumbers.Count -eq 0) {
    $findings.Add('Add a new changelog entry under ## [Unreleased].')
  }
}
if ($findings.Count -gt 0) {
  $findings | ForEach-Object { Write-Output $_ }
  exit 1
}
Write-Output 'Changelog entries under Unreleased pass the contributor review check.'
