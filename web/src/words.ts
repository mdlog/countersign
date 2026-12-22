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

function quorum({ threshold, verifiers }: Policy): string {
  const all = verifiers.length;
  if (threshold < all) return `${threshold} of these ${all} verifiers have`;
  return all === 1 ? "This verifier has" : all === 2 ? "Both verifiers have" : `All ${all} verifiers have`;
}

/**
 * The rule the contract stores. It is what the contract says, and only its
 * source shows that its upgrade function keeps to it, so say no more.
 */
export function policySentence(policy: Policy): string {
  const change =
    policy.notice === null
      ? "The policy can never be replaced."
      : `Another policy can take over no sooner than ${duration(policy.notice)} after it is announced here.`;
  return `The policy this contract stores: ${lower(quorum(policy))} to reproduce new code, and none may object. ${change} Whether its upgrade function really asks them can only be seen in its source.`;
}

const lower = (text: string): string => text.charAt(0).toLowerCase() + text.slice(1);

export interface Change {
  /** Whether it could make the policy worthless. */
  grave: boolean;
  text: string;
}

/** What an announced policy would change for the people using the contract. */
export function policyChanges(now: Policy, next: Policy): Change[] {
  const changes: Change[] = [];
  if (next.registry !== now.registry) {
    changes.push({
      grave: true,
      text: `It asks another registry, ${next.registry}. A registry can answer whatever its author likes, in any verifier’s name.`,
    });
  }
  if (next.threshold !== now.threshold || next.verifiers.join() !== now.verifiers.join()) {
    changes.push({ grave: false, text: `It takes ${next.threshold} of: ${next.verifiers.map(short).join(", ")}.` });
  }
  if (next.notice !== now.notice) {
    const shorter = next.notice !== null && now.notice !== null && next.notice < now.notice;
    changes.push({
      grave: shorter,
      text:
        next.notice === null
          ? "It can never be replaced."
          : `The next change would take ${duration(next.notice)} of notice${now.notice === null ? "" : `, not ${duration(now.notice)}`}.`,
    });
  }
  return changes.length ? changes : [{ grave: false, text: "It is the same as the one in force." }];
}

export const day = (date: string): string =>
  new Date(`${date}T00:00:00Z`).toLocaleDateString("en-GB", { dateStyle: "long", timeZone: "UTC" });

/** Whether a statement is an objection to code counted under `recipe`. */
export const isObjection = (said: Said, recipe: string | null): boolean =>
  said.kind === "mismatch" && (recipe === null || said.recipe === recipe);

export function saidSentence(said: Said, recipe: string | null): string {
  switch (said.kind) {
    case "reproduced":
      return said.recipe === recipe || recipe === null
        ? "Rebuilt it and got the same bytes"
        : "Rebuilt it from another recipe and got the same bytes";
    case "mismatch":
      return isObjection(said, recipe)
        ? `Rebuilt it and got other bytes: ${shortHash(said.got)}`
        : `Followed another recipe and got other bytes: ${shortHash(said.got)}`;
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
      detail: `${tally.confirmations} of ${all} verifiers followed the same recipe and got exactly these bytes. None of them got anything else from it.`,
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
  if (!report.facts) {
    return {
      tone: "open",
      title: "Its code could not be read",
      detail: "The network did not give this page the contract’s code, or the code is not put together the usual way. So nothing can be said about how it was built or whether it can be replaced.",
    };
  }
  const recorded = report.facts.recipe
    ? "The code records how it was built, so anyone with the source can check it."
    : "The code does not say how it was built, so nobody can check it against source.";
  const replace = report.facts.canReplaceItself
    ? "It is able to replace its own code. No Countersign policy is stored that would stop a replacement nobody has checked."
    : "It has no way to replace its own code.";
  return { tone: "open", title: "No verifiers named", detail: `${recorded} ${replace}` };
}

/** For a contract that stores what the guard would never store. */
export const oddPolicyVerdict: Verdict = {
  tone: "bad",
  title: "Its policy is not a real one",
  detail: "The contract stores something under the guard’s name that the guard would never accept, such as a rule that no verifier has to be asked. So it does not use the guard, and nothing it says about verifiers can be relied on.",
};

/** For a contract whose policy asks a registry this page does not know. */
export function strangeRegistryVerdict(policy: Policy): Verdict {
  return {
    tone: "bad",
    title: "It asks a registry this page does not know",
    detail: `The contract names ${policy.verifiers.length === 1 ? "a verifier" : `${policy.verifiers.length} verifiers`}, but takes their word from a registry of its own choice. Such a registry can answer whatever its author likes, so its answers are not shown.`,
  };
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
