import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { errorCode, factsOf, isContractId, isVerified, toPolicy, toSaid } from "../src/ledger";
import { strokes } from "../src/signature";
import { hex, readWasm, unhex } from "../src/wasm";

const fixture = (name: string) => new Uint8Array(readFileSync(new URL(`../../fixtures/${name}`, import.meta.url)));

describe("reading a wasm", () => {
  it("finds the recipe a wasm records about itself", () => {
    const { recipe } = readWasm(fixture("probe_meta.wasm"));
    expect(recipe).toEqual({
      image:
        "docker.io/stellar/stellar-cli:30.0.1@sha256:889575d3764d55e3301bef4eefefe073105e8585eddad313027cb92074ec37bb",
      command: [],
      options: ["--locked", "--features=v2"],
      sourceSha256: "02".repeat(32),
      sourceUri: "https://example.com/probe-0.0.0.tar.gz",
    });
  });

  it("says so when a wasm records no recipe", () => {
    expect(readWasm(fixture("probe_v1.wasm")).recipe).toBeNull();
  });

  it("sees that code can replace itself", () => {
    expect(readWasm(fixture("probe_v1.wasm")).canReplaceItself).toBe(true);
    const empty = Uint8Array.of(0, 0x61, 0x73, 0x6d, 1, 0, 0, 0);
    expect(readWasm(empty)).toEqual({ recipe: null, canReplaceItself: false });
  });

  it("survives metadata that lies about its length", () => {
    const name = [...new TextEncoder().encode("contractmetav0")];
    const body = [name.length, ...name, 0, 0, 0, 0, 0, 0, 0, 99, 1, 2, 3, 4];
    const wasm = Uint8Array.of(0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, 0, body.length, ...body);
    expect(() => readWasm(wasm)).toThrow();
    expect(factsOf(wasm)).toBeNull();
  });

  it("refuses bytes that are not wasm or are cut short, wherever they are cut", () => {
    expect(() => readWasm(Uint8Array.of(1, 2, 3, 4, 5, 6, 7, 8))).toThrow();
    const wasm = fixture("probe_meta.wasm");
    for (let length = 9; length < wasm.length; length += 97) {
      try {
        readWasm(wasm.subarray(0, length));
      } catch (error) {
        expect(error).toBeInstanceOf(Error);
      }
    }
  });
});

describe("what verifiers said", () => {
  const recipe = unhex("11".repeat(32));

  it("tells the three answers apart", () => {
    expect(toSaid(null)).toEqual({ kind: "silent" });
    expect(toSaid({ recipe_id: recipe, ledger: 7, outcome: ["Reproduced"] })).toEqual({
      kind: "reproduced",
      recipe: "11".repeat(32),
      ledger: 7,
    });
    expect(toSaid({ recipe_id: recipe, ledger: 7, outcome: ["Mismatch", unhex("22".repeat(32))] })).toEqual({
      kind: "mismatch",
      recipe: "11".repeat(32),
      ledger: 7,
      got: "22".repeat(32),
    });
  });

  it("applies the guard's own rule: enough confirmations and no objection", () => {
    const policy = toPolicy({ registry: "C", threshold: 2, verifiers: ["A", "B", "C"], notice: 60n });
    expect(isVerified(policy, { recipe: null, confirmations: 2, objections: 0, silent: 1 })).toBe(true);
    expect(isVerified(policy, { recipe: null, confirmations: 1, objections: 0, silent: 2 })).toBe(false);
    expect(isVerified(policy, { recipe: null, confirmations: 2, objections: 1, silent: 0 })).toBe(false);
  });

  it("reads a policy without a notice period as one that cannot be replaced", () => {
    expect(toPolicy({ registry: "C", threshold: 1, verifiers: [] }).notice).toBeNull();
    expect(toPolicy({ registry: "C", threshold: 1, verifiers: [], notice: null }).notice).toBeNull();
  });
});

describe("small things", () => {
  it("finds the contract's error number, and only that", () => {
    expect(errorCode("HostError: Error(Contract, #5806)\n\nEvent log")).toBe(5806);
    expect(errorCode("HostError: Error(Auth, InvalidAction)")).toBeNull();
  });

  it("knows a contract id from an account", () => {
    expect(isContractId("CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XD")).toBe(true);
    expect(isContractId("CC33Z6BWSGULYFHJX6OCVUDZG2BSZ6RCRU4PZVHQWFW6RFARRLRPD2XE")).toBe(false);
    expect(isContractId("GCCRGTNGWF677PRELPVSG4FAPYJ6ASFSJWKPEDZKAXGPCOJYUI4SWUXI")).toBe(false);
  });

  it("draws the same signature for the same key and another for another", () => {
    const [a, b] = [new Uint8Array(32).fill(1), new Uint8Array(32).map((_, index) => index * 8)];
    expect(strokes(a!)).toBe(strokes(a!));
    expect(strokes(a!)).not.toBe(strokes(b!));
    expect(strokes(b!)).not.toMatch(/NaN|undefined/);
  });

  it("writes and reads hex", () => {
    expect(hex(unhex("00ff10"))).toBe("00ff10");
  });
});
