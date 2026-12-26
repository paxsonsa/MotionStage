# Making a release

You need Rust from [rustup](https://rustup.rs) and uv. The license page in Homebrew's Rust is not complete enough to publish.

1. Put the new version in `hub/Cargo.toml`, `python/pyproject.toml`, `python/motionstage/__init__.py` and `cpp/CMakeLists.txt`. `scripts/check_versions.py` tells you which one you forgot.
2. Run every test in the README, and the Blender add-on's tests against this hub.
3. Run the app's tests against this hub, and film something with a real phone. The app is private, so only its owner can do this one.
4. Push a tag like `v3.1.0`. GitHub builds the Python package and the C++ client for macOS, Windows and Linux, and puts them in a draft release.
5. Look at the draft, then publish it.
6. Upload the wheels to PyPI with `uv publish`.
7. Release the Blender add-on with the new hub. Its README says how.

Once a hub is released, the app has to work with it from then on.
