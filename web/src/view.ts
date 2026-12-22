import { StrKey } from "@stellar/stellar-sdk";
import { h, svg } from "./dom";
import type { CodeReport, ContractReport, NetworkName, VerifierSays } from "./ledger";
import { HEIGHT, WIDTH, strokes } from "./signature";
import { codeVerdict, policySentence, saidSentence, short, unguardedVerdict, type Verdict } from "./words";

const keyOf = (address: string): Uint8Array =>
  address.startsWith("G") ? StrKey.decodeEd25519PublicKey(address) : StrKey.decodeContract(address);

export const explorer = (network: NetworkName, kind: "contract" | "account" | "tx", id: string): string =>
  `https://stellar.expert/explorer/${network === "mainnet" ? "public" : "testnet"}/${kind}/${id}`;

export function outside(href: string, text: string, className = ""): HTMLAnchorElement {
  return h("a", { href, target: "_blank", rel: "noreferrer", class: className }, text);
}

function signature(address: string, struck: boolean): SVGElement {
  const parts = [svg("path", { d: strokes(new Uint8Array(keyOf(address))), pathLength: "1", class: "ink" })];
  if (struck) parts.push(svg("path", { d: `M4 ${HEIGHT - 12} L${WIDTH - 8} 14`, pathLength: "1", class: "strike" }));
  return svg("svg", { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, "aria-hidden": "true" }, ...parts);
}

function line({ verifier, said }: VerifierSays, network: NetworkName): HTMLElement {
  return h(
    "li",
    { class: `line ${said.kind}` },
    h("div", { class: "sign" }, said.kind === "silent" ? null : signature(verifier, said.kind === "mismatch")),
    outside(explorer(network, verifier.startsWith("G") ? "account" : "contract", verifier), short(verifier), "id"),
    h("p", {}, saidSentence(said)),
    said.kind !== "silent" && h("p", { class: "aside" }, `Recorded in ledger ${said.ledger.toLocaleString("en")}`),
  );
}

export function signatures(code: CodeReport, network: NetworkName): HTMLElement {
  return h("ul", { class: "lines" }, ...code.says.map((says) => line(says, network)));
}

export function verdict({ tone, title, detail }: Verdict, level: "h2" | "h3" = "h2"): HTMLElement {
  return h("div", { class: `verdict ${tone}` }, h(level, {}, title), h("p", {}, detail));
}

function facts(report: ContractReport): HTMLElement {
  const recipe = report.facts?.recipe;
  const row = (name: string, ...value: (Node | string)[]) => [h("dt", {}, name), h("dd", {}, ...value)];
  return h(
    "dl",
    { class: "facts" },
    ...row("Contract", outside(explorer(report.network, "contract", report.id), report.id, "id")),
    ...(report.wasmHash ? row("Runs code", h("span", { class: "id" }, report.wasmHash)) : []),
    ...(recipe
      ? [
          ...row("Built from source archive", h("span", { class: "id" }, recipe.sourceSha256)),
          ...row(
            "With",
            ...[...recipe.image.split("@"), recipe.options.join(" ")]
              .filter(Boolean)
              .map((part) => h("span", { class: "id part" }, part)),
          ),
        ]
      : []),
  );
}

export function contractSheet(report: ContractReport): HTMLElement {
  const { policy, code, pending } = report;
  return h(
    "article",
    { class: "sheet", "aria-label": `Contract ${report.id}` },
    verdict(policy && code ? codeVerdict(policy, code.tally) : unguardedVerdict(report)),
    facts(report),
    code && signatures(code, report.network),
    policy && h("p", { class: "rule" }, policySentence(policy)),
    pending &&
      h(
        "div",
        { class: "pending" },
        h("h3", {}, "Other verifiers have been announced"),
        h(
          "p",
          {},
          `From ${new Date(Number(pending.effectiveAt) * 1000).toLocaleString("en", { dateStyle: "long", timeStyle: "short" })}, `,
          `this contract may switch to ${pending.policy.threshold} of: `,
          h("span", { class: "id" }, pending.policy.verifiers.map(short).join(", ")),
          ".",
        ),
      ),
  );
}
