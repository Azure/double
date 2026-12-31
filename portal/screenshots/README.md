# Portal screenshot records

Each `.json` file in this folder records one picture in the documentation. It is named after the picture, with the service's folder and `--` in front for a picture in a service's folder.

| Field | What it holds |
| --- | --- |
| `file` | The picture, as a path from the repository root. |
| `doc` | The documentation page that shows the picture. |
| `page` | The portal page in the picture, such as `management.html`. |
| `script` | The capture script that takes the picture. |
| `inputs` | Optional. Other files and folders that the picture draws on, such as a fixture that the script reads. |

To retake a picture, read the capture script that its record names, and run it.
