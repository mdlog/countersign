import { StrKey } from "@stellar/stellar-sdk";
import { h, svg } from "./dom";
import type { CodeReport, ContractReport, NetworkName, VerifierSays } from "./ledger";
import { HEIGHT, WIDTH, strokes } from "./signature";
import { codeVerdict, isObjection, oddPolicyVerdict, policyChanges, policySentence, saidSentence, short, strangeRegistryVerdict, unguardedVerdict, type Verdict } from "./words";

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

function line({ verifier, said }: VerifierSays, recipe: string | null, network: NetworkName): HTMLElement {
  const objects = isObjection(said, recipe);
  // Other bytes from another recipe says nothing about this one: no signature.
  const signed = said.kind === "reproduced" || objects;
  return h(
    "li",
    { class: `line ${objects ? "mismatch" : signed ? "reproduced" : "silent"}` },
    h("div", { class: "sign" }, signed && signature(verifier, objects)),
    outside(explorer(network, verifier.startsWith("G") ? "account" : "contract", verifier), short(verifier), "id"),
    h("p", {}, saidSentence(said, recipe)),
    said.kind !== "silent" && h("p", { class: "aside" }, `Recorded in ledger ${said.ledger.toLocaleString("en")}`),
  );
}

export function signatures(code: CodeReport, network: NetworkName): HTMLElement {
  return h("ul", { class: "lines" }, ...code.says.map((says) => line(says, code.tally.recipe, network)));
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
    ...(report.policy
      ? row("Asks registry", outside(explorer(report.network, "contract", report.policy.registry), report.policy.registry, "id"))
      : []),
  );
}

function judge(report: ContractReport): Verdict {
  const { policy, code } = report;
  if (report.oddPolicy) return oddPolicyVerdict;
  if (!policy || !report.wasmHash) return unguardedVerdict(report);
  return code ? codeVerdict(policy, code.tally) : strangeRegistryVerdict(policy);
}

export function contractSheet(report: ContractReport): HTMLElement {
  const { policy, code, pending } = report;
  return h(
    "article",
    { class: "sheet", "aria-label": `Contract ${report.id}` },
    verdict(judge(report)),
    policy &&
      pending &&
      h(
        "div",
        { class: "pending" },
        h("h3", {}, "Another policy has been announced"),
        h(
          "p",
          {},
          `From ${new Date(Number(pending.effectiveAt) * 1000).toLocaleString("en", { dateStyle: "long", timeStyle: "short" })}, this contract may switch to it at any moment. What would change:`,
        ),
        h(
          "ul",
          {},
          ...policyChanges(policy, pending.policy).map(({ grave, text }) => h("li", { class: grave ? "grave" : "" }, text)),
        ),
      ),
    facts(report),
    code && !report.oddPolicy && signatures(code, report.network),
    policy && !report.oddPolicy && h("p", { class: "rule" }, policySentence(policy)),
  );
}
