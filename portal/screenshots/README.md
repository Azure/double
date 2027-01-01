# Portal screenshot records

Each `.json` file in this folder records one picture in the documentation. It is named after the picture, with the service's folder and `--` in front for a picture in a service's folder.

| Field | What it holds |
| --- | --- |
| `file` | The picture, as a path from the repository root. |
| `doc` | The documentation page that shows the picture. |
| `page` | The portal page in the picture, such as `management.html`. |
| `script` | The capture script that takes the picture. |
| `inputs` | Optional. Other files and folders that the picture draws on, such as the data that the script seeds. |
| `uncovered` | Optional. `true` when no script takes the picture. Only the pictures that [issue 1260](https://github.com/Azure/double/issues/1260) tracks may set it. |
| `portal` | Optional. `false` for a picture of something other than the portal. |
| `fingerprint` | Written by the command. Don't edit it. |

[`cargo xtask screenshots`](../../docs/xtask.md#cargo-xtask-screenshots) retakes the pictures from the real `azure-double` executable.
