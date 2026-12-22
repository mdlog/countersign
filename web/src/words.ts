/** Turning what the ledger says into sentences. No DOM here, so it is tested. */
import { isVerified, type Attempt, type ContractReport, type Policy, type Said, type Tally } from "./ledger";

export const short = (id: string): string => `${id.slice(0, 4)}…${id.slice(-4)}`;
export const shortHash = (hash: string): string => `${hash.slice(0, 8)}…${hash.slice(-8)}`;

export function duration(seconds: bigint): string {
  const units: [bigint, string][] = [
    [86_400n, "day"],
    [3_600n, "hour"],
    [60n, "minute"],
    [1n, "second"],
  ];
  for (const [size, name] of units) {
    if (seconds >= size && seconds % size === 0n) {
      const count = seconds / size;
      return `${count} ${name}${count === 1n ? "" : "s"}`;
    }
  }
  return `${seconds} seconds`;
}

/** The contract's rule, for the people who use it. */
export function policySentence({ notice, threshold, verifiers }: Policy): string {
  const all = verifiers.length;
  let who = `${threshold} of these ${all} verifiers have`;
  if (threshold === all) who = all === 1 ? "This verifier has" : all === 2 ? "Both verifiers have" : `All ${all} verifiers have`;
  const change =
    notice === null
      ? "Its verifiers can never be replaced."
      : `Other verifiers can take over no sooner than ${duration(notice)} after they are announced here.`;
  return `${who} to reproduce new code, and none may object, before this contract will run it. ${change}`;
}

export const day = (date: string): string =>
  new Date(`${date}T00:00:00Z`).toLocaleDateString("en-GB", { dateStyle: "long", timeZone: "UTC" });

export function saidSentence(said: Said): string {
  switch (said.kind) {
    case "reproduced":
      return "Rebuilt it and got the same bytes";
    case "mismatch":
      return `Rebuilt it and got other bytes: ${shortHash(said.got)}`;
    case "silent":
      return "Has not said anything about this code";
  }
}

export interface Verdict {
  tone: "good" | "bad" | "open";
  title: string;
  detail: string;
}

export function codeVerdict(policy: Policy, tally: Tally): Verdict {
  const all = policy.verifiers.length;
  if (isVerified(policy, tally)) {
    return {
      tone: "good",
      title: "Countersigned",
      detail: `${tally.confirmations} of ${all} verifiers rebuilt this code from its recipe and got exactly these bytes. Nobody objects.`,
    };
  }
  if (tally.objections > 0) {
    return {
      tone: "bad",
      title: "Objected to",
      detail: `${tally.objections} of ${all} verifiers followed the recipe and got something else.`,
    };
  }
  return {
    tone: "open",
    title: "Not countersigned",
    detail: `${tally.confirmations} of ${all} verifiers have rebuilt this code. It takes ${policy.threshold}.`,
  };
}

/** For a contract that stores no policy, what can still be said about it. */
export function unguardedVerdict(report: ContractReport): Verdict {
  if (!report.wasmHash) {
    return {
      tone: "open",
      title: "No code of its own",
      detail: "This contract is built into the network or runs code another contract points at, so there is no wasm here to rebuild.",
    };
  }
  const recorded = report.facts?.recipe
    ? "The code records how it was built, so anyone with the source can check it."
    : "The code does not say how it was built, so nobody can check it against source.";
  const replace = report.facts?.canReplaceItself
    ? "It is able to replace its own code. No Countersign policy is stored that would stop a replacement nobody has checked."
    : "It has no way to replace its own code.";
  return { tone: "open", title: "No verifiers named", detail: `${recorded} ${replace}` };
}

const REASONS: Record<number, string> = {
  5806: "Fewer of the vault's verifiers have reproduced this code than the vault asks for.",
  5807: "One of the vault's verifiers rebuilt the recipe and got other bytes.",
};

export function attemptVerdict(attempt: Attempt): Verdict {
  if (attempt.outcome === "accepted") {
    return {
      tone: "good",
      title: "The vault would accept",
      detail: "Enough verifiers reproduced this code and none objects, so the upgrade would go through.",
    };
  }
  const reason = attempt.code === null ? undefined : REASONS[attempt.code];
  return {
    tone: "bad",
    title: attempt.code === null ? "The network refused" : `The vault refused, with error ${attempt.code}`,
    detail: reason ?? attempt.detail.split("\n")[0] ?? "",
  };
}
