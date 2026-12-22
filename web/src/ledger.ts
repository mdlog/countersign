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

export function toPolicy(value: Native): Policy {
  return {
    notice: value.notice === undefined || value.notice === null ? null : BigInt(value.notice as bigint),
    registry: value.registry as string,
    threshold: Number(value.threshold),
    verifiers: value.verifiers as string[],
  };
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
    return this.server.simulateTransaction(transaction);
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
    const found = await this.server.getLedgerEntries(new Contract(id).getFootprint());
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
    const stored = (name: string): Native | null => {
      const item = storage?.find(({ key }) => key.type === "scvSymbol" && scValToNative(key) === name);
      return item ? (scValToNative(item.val) as Native) : null;
    };
    const wasmHash = executable.type === "contractExecutableWasm" ? hex(executable.wasmHash.value) : null;
    const [current, next] = [stored("cs_policy"), stored("cs_next")];
    const policy = current ? toPolicy(current) : null;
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
      pending: next
        ? { effectiveAt: BigInt(next.effective_at as bigint), policy: toPolicy(next.policy as Native) }
        : null,
      code,
      latestLedger: found.latestLedger,
    };
  }

  private async facts(hash: string): Promise<WasmFacts | null> {
    const key = xdr.LedgerKey.contractCode(new xdr.LedgerKeyContractCode({ hash: new xdr.Hash(unhex(hash)) }));
    const found = await this.server.getLedgerEntries(key);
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
