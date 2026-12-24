# projects

Products of app-source live here as independent directories:

```text
projects/<product>/
├── src/                    # Product source code
├── release.manifest.json   # Required release manifest (Action Worker contract)
├── deploy.json             # Optional deploy manifest
└── follows.json            # Optional follow/dependency declaration
```

Product directory names must be 1 to 64 characters, start with a letter or
digit, and use only letters, digits, `.`, `_`, `-`. Each product owns its
source code, dependencies, lock files, version sequence and release target.

Action Worker discovers products automatically from existing
`release.manifest.json`, `deploy.json` or `follows.json` files. There is no
product registry here: no placeholder products, no fake builds and no
duplicate discovery mechanism are allowed. An empty `projects/` directory is
valid and means the repository currently has no products.
