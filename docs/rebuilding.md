# A rebuild is not automatically a build from source

`./scripts/prove-cache-refusal.sh` shows this on your machine in three to six minutes. An author builds altered code once, puts the innocent source file back, and publishes an archive that also contains the build directory. A verifier who unpacks that archive and replays the recorded command, exactly as SEP-58's appendix A shows, gets the altered code back: cargo finds its own bookkeeping, compiles none of the project's crates, and the "reproduced" wasm is byte for byte the one from the altered source. Measured here with cargo 1.100.1 in `stellar/stellar-cli:30.0.1`.

This tool asks the image's own cargo where the build will write (`cargo metadata`) and refuses an archive that already contains that directory. Checking for wasm files that were present before the build is not enough: the script's second half leaves the finished wasm out of the archive, the wasm then appears during the build, and it is still the altered code.

## What the tool does about it, and about the rest

- It checks the archive's hash before unpacking, refuses entries that would be written outside the unpack directory or through a link, and never follows links.
- It accepts build images only from repositories the verifier names, by default `docker.io/stellar/stellar-cli`, and pins the image's own Rust toolchain. A dishonest image could print any bytes it likes.
- It fetches the dependencies first and then takes the container off the network, so that the compile cannot download the bytes it is supposed to produce. `--online-build` leaves the network on for a contract that cannot be built without it.
- Nothing from the archive runs while there is a network. That takes more than it seems: a `.cargo/config.toml` can name a program to run in place of the compiler, and cargo runs it even for `cargo fetch`. So the fetch is started outside the source, where cargo does not see that file. A source whose dependencies can only be found through its own configuration, such as a private package registry, is therefore not rebuilt.
- The container has no Linux capabilities, cannot gain privileges, and has a limit on processes. It is removed before the result is read, so that nothing left running can swap it. If it cannot be removed, there is no result.
- It takes the result only from the directories where the Stellar CLI puts one. A wasm lying elsewhere in the source does not count.
- It lists what in the source has a say in what runs during the build, under `ran_during_build` in its report: the workspace's build scripts and procedural macros, and a cargo configuration at its top. They can put anything into the wasm. A match then means "this source, including those programs, gives this wasm", so read them too. Those of its dependencies are not listed.

`cargo test -p stellar-countersign --test sandbox -- --ignored` tries, with Docker, a source that downloads its code while building, one that does so through a compiler wrapper, and one that plants a finished wasm, and checks that no container is left running.

The build still runs code from the archive on the verifier's machine. A container is not a wall. Run a verifier on a machine you can throw away, holding a key that has only enough XLM for fees.
