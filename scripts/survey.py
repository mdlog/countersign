#!/usr/bin/env python3
"""Count, among the contracts on Stellar mainnet, how many can change their own
code and how many of those let anyone rebuild it.

    python3 scripts/survey.py              # fetches the data (about 50 MB)
    python3 scripts/survey.py DIRECTORY    # uses a clone you already have

The data is github.com/stellar-experimental/contract-wasms, which downloads
mainnet's contract code every day: for each wasm its host function imports, its
metadata, and the contracts seen running it. Its authors call that last list
"a best guess from daily downloads", so the numbers of contracts are too low
rather than exact.
"""
import collections
import json
import pathlib
import subprocess
import sys
import tempfile

SOURCE = "https://github.com/stellar-experimental/contract-wasms"
COMMIT = "c45ca08c50fc9910472833adc80175ce114b2dab"  # 2026-12-22
PARTS = ["imports", "instances", "meta"]
# The host functions that replace a contract's own code.
REPLACE = {"update_current_contract_wasm", "update_current_contract_executable_ref"}


def fetch(directory):
    def git(*arguments):
        subprocess.run(["git", "-C", directory, *arguments], check=True)

    git("init", "--quiet")
    git("sparse-checkout", "set", *PARTS)
    git("fetch", "--quiet", "--depth=1", "--filter=blob:none", SOURCE, COMMIT)
    git("checkout", "--quiet", "FETCH_HEAD")


def load(directory, part):
    for path in (pathlib.Path(directory) / part).glob("*.json"):
        yield path.stem, json.loads(path.read_text())


def survey(directory):
    replaces = {wasm for wasm, names in load(directory, "imports") if REPLACE & set(names)}
    wasms = sum(1 for _ in load(directory, "imports"))
    recipe, public = set(), set()
    for wasm, entries in load(directory, "meta"):
        keys = {entry["sc_meta_v0"]["key"] for entry in entries or [] if "sc_meta_v0" in entry}
        if {"bldimg", "source_sha256"} <= keys:
            recipe.add(wasm)
            if "source_uri" in keys:
                public.add(wasm)
    ran = collections.defaultdict(set)
    for wasm, contracts in load(directory, "instances"):
        for contract in contracts or []:
            ran[contract].add(wasm)
    changed = {contract for contract, seen in ran.items() if len(seen) > 1}
    return {
        "source": SOURCE,
        "commit": COMMIT,
        "date": "2026-12-22",
        "wasms": wasms,
        "wasms_that_can_replace_themselves": len(replaces),
        "wasms_with_recipe": len(recipe),
        "wasms_with_recipe_and_public_source": len(public),
        "contracts": len(ran),
        "contracts_that_can_replace_themselves": sum(1 for seen in ran.values() if seen & replaces),
        "contracts_changed": len(changed),
        "contracts_changed_with_recipe": sum(1 for contract in changed if ran[contract] & recipe),
    }


if __name__ == "__main__":
    if len(sys.argv) > 1:
        found = survey(sys.argv[1])
    else:
        with tempfile.TemporaryDirectory(prefix="countersign-survey.") as directory:
            fetch(directory)
            found = survey(directory)
    print(json.dumps(found, indent=2))
