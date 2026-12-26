# Releasing

You need Rust, uv and CMake to run the tests. GitHub builds the packages.

1. Set the new version in `hub/Cargo.toml`, `python/pyproject.toml`, `python/motionstage/__init__.py` and `cpp/CMakeLists.txt`. `scripts/check_versions.py` checks that they match. Run `cargo update --workspace` in `hub` to put the new version into `Cargo.lock`, and commit all of it.
2. Run all tests from the README, and the Blender add-on's tests against this hub.
3. Run the app's tests against this hub and record a take with a real device. The app's repository is private, so this step is for its maintainer.
4. Push a tag such as `v3.1.0`. GitHub builds the Python package and the C++ client for Macs with Apple silicon and for Windows and Linux on x64, and adds them to a draft release.
5. Check the draft and publish it.
6. Download the wheels from the release and upload them to PyPI: `gh release download v3.1.0 --pattern "*.whl" --dir dist/release`, then `uv publish dist/release/*.whl`. Don't upload a wheel that you built yourself, because its hub contains paths from your computer.
7. Release the Blender add-on with the new hub, as described in its README.

After a hub version is released, every later version of the app has to work with it.
