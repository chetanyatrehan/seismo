# License files for crates that ship without them

Some crates leave their license files out of the package on crates.io. Their code is still
compiled into seismo.exe, so `scripts/third-party-notices.ps1` takes their license files
from here instead. Each folder is named after the crate's repository (`owner-repo`) and
holds the files copied unchanged from that repository.

| Folder | Crates | Copied from |
| --- | --- | --- |
| `AccessKit-accesskit` | accesskit, accesskit_consumer, accesskit_windows, accesskit_winit | github.com/AccessKit/accesskit at tag `accesskit-v0.25.2` |
| `DioxusLabs-taffy` | taffy | github.com/DioxusLabs/taffy at tag `v0.15.1` |
| `DoumanAsh-clipboard-win` | clipboard-win | github.com/DoumanAsh/clipboard-win, default branch (the repository has no tags) |
| `nical-lyon` | lyon_algorithms, lyon_extra, lyon_geom, lyon_path | github.com/nical/lyon, default branch (no tag for these versions) |

When the notices script reports a crate without license files, add its repository's
license files here the same way, and a row to this table.
