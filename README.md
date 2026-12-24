# app-source

fongap-labs multi-product open-source application source repository.

Each product lives in its own directory under `projects/` and is maintained,
built and released independently:

```text
projects/<product>/
├── src/
├── release.manifest.json
└── deploy.json / follows.json  (optional)
```

Responsibilities:

- Product source code, resources, dependencies and versions: owned by each
  product directory.
- Central governance, CI, build, packaging and publishing: provided by
  [fongap-labs/action-worker](https://github.com/fongap-labs/action-worker).
- The release manifest (`release.manifest.json`) connects a product to the
  central release pipeline.

Adding a product: add a product directory under `projects/` with the required
manifest, following the Action Worker release manifest contract. No product
registry, no placeholder products and no duplicate central capabilities are
created in this repository.

License: MIT (see LICENSE).
