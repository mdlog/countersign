import { describe, expect, it } from "vitest";
import type { ContractReport, Policy } from "../src/ledger";
import { attemptVerdict, codeVerdict, duration, isObjection, policyChanges, policySentence, saidSentence, strangeRegistryVerdict, unguardedVerdict } from "../src/words";

const policy: Policy = { notice: 60n, registry: "C", threshold: 2, verifiers: ["A", "B", "C"] };

describe("what the page says", () => {
  it("calls code countersigned only by the contract's own rule", () => {
    expect(codeVerdict(policy, { recipe: "r", confirmations: 2, objections: 0, silent: 1 }).tone).toBe("good");
    expect(codeVerdict(policy, { recipe: "r", confirmations: 2, objections: 1, silent: 0 }).tone).toBe("bad");
    const waiting = codeVerdict(policy, { recipe: "r", confirmations: 1, objections: 0, silent: 2 });
    expect(waiting.tone).toBe("open");
    expect(waiting.detail).toContain("It takes 2");
  });

  it("shows what a verifier got instead", () => {
    expect(saidSentence({ kind: "mismatch", recipe: "r", ledger: 1, got: "ab".repeat(32) }, "r")).toContain("abababab…");
  });

  it("explains a refusal it knows and quotes one it does not", () => {
    expect(attemptVerdict({ outcome: "refused", code: 5806, detail: "" }).title).toContain("5806");
    expect(attemptVerdict({ outcome: "refused", code: null, detail: "HostError: x\nlog" }).detail).toBe("HostError: x");
    expect(attemptVerdict({ outcome: "accepted" }).tone).toBe("good");
  });

  it("never calls a contract without a policy verified", () => {
    const report: ContractReport = {
      id: "C",
      network: "mainnet",
      wasmHash: "00",
      facts: { recipe: null, canReplaceItself: true },
      policy: null,
      pending: null,
      oddPolicy: false,
      code: null,
      latestLedger: 1,
    };
    const said = unguardedVerdict(report);
    expect(said.tone).toBe("open");
    expect(said.detail).toContain("does not say how it was built");
    expect(said.detail).toContain("able to replace its own code");
    expect(unguardedVerdict({ ...report, wasmHash: null, facts: null }).title).toBe("No code of its own");
  });

  it("states the contract's rule, and whether its verifiers can change", () => {
    expect(policySentence(policy)).toMatch(/stores: 2 of these 3 verifiers have .* 1 minute after/);
    expect(policySentence({ ...policy, threshold: 2, verifiers: ["A", "B"] })).toContain("both verifiers have");
    expect(policySentence(policy)).toContain("can only be seen in its source");
    expect(policySentence({ ...policy, notice: null })).toContain("can never be replaced");
  });

  it("does not say nobody objects above a verifier who got other bytes elsewhere", () => {
    const other = { kind: "mismatch", recipe: "other", ledger: 1, got: "ab".repeat(32) } as const;
    expect(isObjection(other, "r")).toBe(false);
    expect(isObjection({ ...other, recipe: "r" }, "r")).toBe(true);
    expect(saidSentence(other, "r")).toMatch(/^Followed another recipe/);
    expect(codeVerdict(policy, { recipe: "r", confirmations: 2, objections: 0, silent: 1 }).detail).toMatch(/from it\.$/);
  });

  it("puts a change of registry or a shorter notice in front of people", () => {
    const next = { ...policy, registry: "C2", notice: 1n };
    const changes = policyChanges(policy, next);
    expect(changes.map(({ grave }) => grave)).toEqual([true, true]);
    expect(changes[0]!.text).toContain("another registry, C2");
    expect(changes[1]!.text).toContain("1 second of notice, not 1 minute");
    expect(policyChanges(policy, { ...policy, verifiers: ["A", "D"] })).toHaveLength(1);
    expect(policyChanges(policy, policy)[0]!.text).toContain("the same");
  });

  it("does not repeat the answers of a registry it does not know", () => {
    expect(strangeRegistryVerdict(policy)).toMatchObject({ tone: "bad" });
  });

  it("makes no claim about code it could not read", () => {
    const unread: ContractReport = {
      id: "C",
      network: "mainnet",
      wasmHash: "00",
      facts: null,
      policy: null,
      pending: null,
      oddPolicy: false,
      code: null,
      latestLedger: 1,
    };
    const { detail } = unguardedVerdict(unread);
    expect(detail).toContain("nothing can be said");
    expect(detail).not.toContain("no way to replace");
  });

  it("writes periods the way people do", () => {
    expect([60n, 90n, 3_600n, 604_800n].map(duration)).toEqual(["1 minute", "90 seconds", "1 hour", "7 days"]);
  });
});
