# Find code that matches reference sources

The source-similarity check compares a source tree with reference sources, such as the client libraries and specifications a service was built from. It reports each span of code that appears in both, with its location in each tree, so a maintainer can review it. A match doesn't decide whether copying occurred: short, common, or generated code can match without being copied, and copied code can be changed until it no longer matches. The check exits with 0 whether or not it finds matches. Its code is in [`factory/checks/source-similarity`](../../../factory/checks/source-similarity), and its [tests](../../../factory/checks/source-similarity/tests/similarity.rs) run the built check.

## Run the check

From the workspace root, build the check and run it on the fixture trees:

```powershell
cargo build --locked -p factory-source-similarity-check --bin source-similarity
target/debug/source-similarity --source factory/fixtures/source-similarity/source --references factory/fixtures/source-similarity/references --report -
```

The check writes a JSON report to the file named by `--report`, or to standard output when the name is `-`. It exits with 1 when it can't read a tree or write the report, including when a tree's path isn't Unicode and so can't appear in JSON. It exits with 2 when the arguments are wrong, such as an unknown flag, a `--min-lines` value that isn't a positive whole number, or an argument that isn't Unicode.

## What counts as a match

The check compares *significant lines*: lines that contain at least one letter or digit. Blank lines and lines with only punctuation, such as a lone `}`, are left out, so a span can cross them. A match is a run of at least six consecutive significant lines that appear in the same order in a source file and a reference file. To report shorter runs, pass `--min-lines <n>`.

Each match is as long as the shared run allows, and a longer run is reported once rather than as overlapping pieces. When the same run appears in several places, the report lists each pair of places.

A match has one of two kinds:

| Kind | Meaning |
|---|---|
| `exact` | Every line is identical, including its whitespace. |
| `normalized` | Every line is identical after whitespace at each end is removed and each run of spaces and tabs inside becomes one space, and at least one line differs before that. Re-indented code matches this way. |

The check reads every file in both trees except those under a `.git` directory, and it doesn't follow symbolic links. It skips files that aren't UTF-8 text and lists them in the report, so a reviewer can see what wasn't compared.

## Read the report

```json
{
  "source": "<absolute path>",
  "references": "<absolute path>",
  "min_lines": 6,
  "matches": [
    {
      "kind": "exact",
      "lines": 8,
      "source": { "file": "src/backoff.rs", "start": 10, "end": 18 },
      "reference": { "file": "sdk/retry.rs", "start": 7, "end": 15 }
    }
  ],
  "skipped": { "source": [], "references": [] }
}
```

`lines` is the number of significant lines in the match. `start` and `end` are the line numbers of the first and last of them, counting every line in the file from 1. File paths are relative to the tree they belong to and use `/`. Matches are listed by source file, then by line.

The report has no score and no field that says code was copied. The reviewer opens both locations and decides.
