/**
 * Everything this page knows comes from here: questions to a Stellar RPC
 * server. Nothing is signed and nothing is sent. The one thing that looks like
 * an action, trying an upgrade, is a simulation: the network's own code runs
 * the contract as if the admin had asked, and says what would have happened.
 */
import {
  Account,
  Address,
  Contract,
  Networks,
  StrKey,
  TransactionBuilder,
  rpc,
  scValToNative,
  xdr,
} from "@stellar/stellar-sdk";
import { hex, readWasm, unhex, type WasmFacts } from "./wasm";

export type NetworkName = "testnet" | "mainnet";

const NETWORKS: Record<NetworkName, { url: string; passphrase: string }> = {
  testnet: { url: "https://soroban-testnet.stellar.org", passphrase: Networks.TESTNET },
  mainnet: { url: "https://mainnet.sorobanrpc.com", passphrase: Networks.PUBLIC },
};

export interface Policy {
  /** Seconds between announcing other verifiers and them taking over. */
  notice: bigint | null;
  registry: string;
  threshold: number;
  verifiers: string[];
}

export type Said =
  | { kind: "reproduced"; recipe: string; ledger: number }
  | { kind: "mismatch"; recipe: string; ledger: number; got: string }
  | { kind: "silent" };

export interface VerifierSays {
  verifier: string;
  said: Said;
}

export interface Tally {
  /** The recipe the counts are about. Statements about others are not in them. */
  recipe: string | null;
  confirmations: number;
  objections: number;
  silent: number;
}

export interface CodeReport {
  hash: string;
  tally: Tally;
  says: VerifierSays[];
}

export interface ContractReport {
  id: string;
  network: NetworkName;
  /** `null` for a contract that runs whatever a reference points at. */
  wasmHash: string | null;
  /** `null` when the code could not be read. */
  facts: WasmFacts | null;
  policy: Policy | null;
  pending: { effectiveAt: bigint; policy: Policy } | null;
  /** It stores something under the guard's names that the guard would never store. */
  oddPolicy: boolean;
  /**
   * What the policy's verifiers say. `null` without a policy, and when the
   * policy names a registry that does not run code this page knows: such a
   * registry can put any words into any verifier's mouth.
   */
  code: CodeReport | null;
  latestLedger: number;
}

export type Attempt =
  | { outcome: "refused"; code: number | null; detail: string }
  | { outcome: "accepted" };

/** A problem to show the person as it is written. */
export class Problem extends Error {}

export const isContractId = (text: string): boolean => StrKey.isValidContract(text);

type Native = Record<string, unknown>;

/** The most verifiers the guard lets a policy name. */
const MAX_VERIFIERS = 16;

const isAddress = (value: unknown): value is string =>
  typeof value === "string" && (StrKey.isValidEd25519PublicKey(value) || StrKey.isValidContract(value));

/**
 * The policy stored in a contract, or `null` for anything the guard would
 * refuse to store. A contract that does not use the guard can put what it
 * likes under the guard's name, and "0 of 3 verifiers" must not pass for a
 * quorum.
 */
export function toPolicy(value: unknown): Policy | null {
  if (typeof value !== "object" || value === null) return null;
  const { notice = null, registry, threshold, verifiers } = value as Native;
  if (notice !== null && typeof notice !== "bigint") return null;
  if (typeof registry !== "string" || !StrKey.isValidContract(registry)) return null;
  if (!Array.isArray(verifiers) || !verifiers.every(isAddress)) return null;
  if (verifiers.length > MAX_VERIFIERS || new Set(verifiers).size !== verifiers.length) return null;
  if (typeof threshold !== "number" || threshold < 1 || threshold > verifiers.length) return null;
  return { notice, registry, threshold, verifiers };
}

function toPending(value: unknown): ContractReport["pending"] {
  if (typeof value !== "object" || value === null) return null;
  const { effective_at: effectiveAt, policy: stored } = value as Native;
  const policy = toPolicy(stored);
  return policy && typeof effectiveAt === "bigint" ? { effectiveAt, policy } : null;
}

export function toSaid(value: Native | null | undefined): Said {
  if (!value) return { kind: "silent" };
  const recipe = hex(value.recipe_id as Uint8Array);
  const ledger = Number(value.ledger);
  const [name, got] = value.outcome as [string, Uint8Array?];
  return name === "Reproduced"
    ? { kind: "reproduced", recipe, ledger }
    : { kind: "mismatch", recipe, ledger, got: got ? hex(got) : "" };
}

export const isVerified = (policy: Policy, tally: Tally): boolean =>
  tally.confirmations >= policy.threshold && tally.objections === 0;

/** The contract's own error number in what a failed simulation says. */
export function errorCode(text: string): number | null {
  const found = /Error\(Contract, #(\d+)\)/.exec(text);
  return found ? Number(found[1]) : null;
}

/** The counts in a registry's answer. */
export function toTally(value: Native): Tally {
  return {
    recipe: value.recipe_id ? hex(value.recipe_id as Uint8Array) : null,
    confirmations: Number(value.confirmations),
    objections: Number(value.objections),
    silent: Number(value.silent),
  };
}

/** What wasm says about itself, or `null` if it cannot be read. */
export function factsOf(code: Uint8Array): WasmFacts | null {
  try {
    return readWasm(code);
  } catch {
    return null;
  }
}

/**
 * Ask again when a request fails on its way: a public server drops one now and
 * then, and a page is made of ten. Only for reading, which does no harm twice.
 */
export async function patiently<T>(ask: () => Promise<T>, waits: readonly number[] = [300, 1200]): Promise<T> {
  for (const wait of waits) {
    try {
      return await ask();
    } catch {
      await new Promise((resolve) => setTimeout(resolve, wait));
    }
  }
  return ask();
}

export class Ledger {
  readonly server: rpc.Server;
  /**
   * @param registries Hashes of registry code this page trusts to count. The
   * registry has no way to change its code, so the hash settles it.
   */
  constructor(
    readonly network: NetworkName,
    readonly registries: readonly string[],
  ) {
    this.server = new rpc.Server(NETWORKS[network].url);
  }

  private async simulate(source: string, contract: string, name: string, args: xdr.ScVal[]) {
    const transaction = new TransactionBuilder(new Account(source, "0"), {
      fee: "100",
      networkPassphrase: NETWORKS[this.network].passphrase,
    })
      .addOperation(new Contract(contract).call(name, ...args))
      .setTimeout(60)
      .build();
    return patiently(() => this.server.simulateTransaction(transaction));
  }

  private async call(source: string, contract: string, name: string, args: xdr.ScVal[]): Promise<unknown> {
    const answer = await this.simulate(source, contract, name, args);
    if (rpc.Api.isSimulationError(answer)) throw new Error(answer.error);
    const value = answer.result?.retval;
    return value ? scValToNative(value) : null;
  }

  /** What a policy's verifiers say about one wasm. */
  async code(hash: string, policy: Policy): Promise<CodeReport> {
    const source = policy.verifiers.find((address) => address.startsWith("G"));
    if (!source) throw new Problem("This contract's verifiers are all contracts, which this page cannot ask yet.");
    const wasm = xdr.ScVal.scvBytes(unhex(hash));
    const address = (id: string) => new Address(id).toScVal();
    const [tally, ...statements] = await Promise.all([
      this.call(source, policy.registry, "tally", [wasm, xdr.ScVal.scvVec(policy.verifiers.map(address))]),
      ...policy.verifiers.map((id) => this.call(source, policy.registry, "statement", [address(id), wasm])),
    ]);
    return {
      hash,
      tally: toTally(tally as Native),
      says: policy.verifiers.map((verifier, index) => ({
        verifier,
        said: toSaid(statements[index] as Native | null),
      })),
    };
  }

  /** The instance entry of a contract: which code it runs, and what it stores. */
  private async instance(id: string) {
    const found = await patiently(() => this.server.getLedgerEntries(new Contract(id).getFootprint()));
    const entry = found.entries[0]?.val;
    if (entry?.type !== "contractData" || entry.contractData.val.type !== "scvContractInstance") return null;
    return { latestLedger: found.latestLedger, instance: entry.contractData.val.instance };
  }

  /** Whether a contract is a registry whose code this page knows. */
  private async isKnownRegistry(id: string): Promise<boolean> {
    const executable = (await this.instance(id))?.instance.executable;
    return executable?.type === "contractExecutableWasm" && this.registries.includes(hex(executable.wasmHash.value));
  }

  async contract(id: string): Promise<ContractReport> {
    const found = await this.instance(id);
    if (!found) throw new Problem(`There is no contract ${id} on ${this.network}.`);
    const { executable, storage } = found.instance;
    const stored = (name: string): unknown => {
      const item = storage?.find(({ key }) => key.type === "scvSymbol" && scValToNative(key) === name);
      return item && scValToNative(item.val);
    };
    const wasmHash = executable.type === "contractExecutableWasm" ? hex(executable.wasmHash.value) : null;
    const [current, next] = [stored("cs_policy"), stored("cs_next")];
    const [policy, pending] = [toPolicy(current), toPending(next)];
    const [facts, code] = await Promise.all([
      wasmHash ? this.facts(wasmHash) : null,
      wasmHash && policy && (await this.isKnownRegistry(policy.registry)) ? this.code(wasmHash, policy) : null,
    ]);
    return {
      id,
      network: this.network,
      wasmHash,
      facts,
      policy,
      pending,
      oddPolicy: (current !== undefined && !policy) || (next !== undefined && !pending),
      code,
      latestLedger: found.latestLedger,
    };
  }

  private async facts(hash: string): Promise<WasmFacts | null> {
    const key = xdr.LedgerKey.contractCode(new xdr.LedgerKeyContractCode({ hash: new xdr.Hash(unhex(hash)) }));
    const found = await patiently(() => this.server.getLedgerEntries(key));
    const entry = found.entries[0]?.val;
    return entry?.type === "contractCode" ? factsOf(entry.contractCode.code) : null;
  }

  /** Ask the network what happens if `admin` upgrades `contract` to `hash`. */
  async tryUpgrade(contract: string, admin: string, hash: string): Promise<Attempt> {
    const answer = await this.simulate(admin, contract, "upgrade", [xdr.ScVal.scvBytes(unhex(hash))]);
    if (rpc.Api.isSimulationError(answer)) {
      return { outcome: "refused", code: errorCode(answer.error), detail: answer.error };
    }
    return { outcome: "accepted" };
  }
}
