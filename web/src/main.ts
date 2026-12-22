import "@fontsource-variable/schibsted-grotesk/wght.css";
import "@fontsource-variable/spline-sans-mono/wght.css";
import "./style.css";
import deployment from "../../deployment.json";
import { h } from "./dom";
import { Ledger, Problem, isContractId, type NetworkName, type Policy } from "./ledger";
import survey from "./survey.json";
import { contractSheet, explorer, outside, signatures, verdict } from "./view";
import { attemptVerdict, day, shortHash } from "./words";

const REPO = "https://github.com/mdlog/countersign";
// The registry has not been deployed to mainnet. If the same code ever is, it is
// the same registry.
const registries = [deployment.registry_wasm];
const ledgers: Record<NetworkName, Ledger> = {
  testnet: new Ledger("testnet", registries),
  mainnet: new Ledger("mainnet", registries),
};

function message(error: unknown): string {
  if (error instanceof Problem) return error.message;
  console.error(error);
  return "The Stellar RPC server did not answer as expected. Check your connection and try again in a moment.";
}

const waiting = (text: string) => h("p", { class: "waiting", role: "status" }, text);
const trouble = (text: string) => h("p", { class: "trouble", role: "alert" }, text);

// ------------------------------------------------------- check a contract

const idField = h("input", {
  id: "contract",
  name: "contract",
  autocomplete: "off",
  spellcheck: "false",
  placeholder: "C…",
  "aria-describedby": "contract-help",
});
const networkField = h(
  "select",
  { id: "network", name: "network" },
  h("option", { value: "testnet" }, "Testnet"),
  h("option", { value: "mainnet" }, "Mainnet"),
);
const result = h("div", { class: "result", "aria-live": "polite" });

const link = (network: NetworkName, id: string) => `#/${network}/${id}`;

function readLink(): { network: NetworkName; id: string } | null {
  const found = /^#\/(testnet|mainnet)\/([A-Z2-7]{56})$/.exec(location.hash);
  return found ? { network: found[1] as NetworkName, id: found[2]! } : null;
}

let asked = 0;
async function show(network: NetworkName, id: string): Promise<void> {
  const mine = ++asked;
  idField.value = id;
  networkField.value = network;
  result.replaceChildren(waiting("Asking the ledger…"));
  let shown: Node;
  try {
    if (!isContractId(id)) throw new Problem("That is not a contract ID. One starts with C and has 56 characters.");
    shown = contractSheet(await ledgers[network].contract(id));
  } catch (error) {
    shown = trouble(message(error));
  }
  // An answer to an earlier question must not replace a later one.
  if (mine === asked) result.replaceChildren(shown);
}

function submit(event: Event): void {
  event.preventDefault();
  const [network, id] = [networkField.value as NetworkName, idField.value.trim()];
  const target = link(network, id);
  if (isContractId(id) && location.hash !== target) location.hash = target; // which shows it
  else void show(network, id);
}

const example = (text: string, id: string) => h("a", { href: link("testnet", id) }, text);

const checker = h(
  "section",
  { class: "checker", "aria-labelledby": "question" },
  h("h1", { id: "question" }, "Who has rebuilt this contract’s code from source?"),
  h(
    "form",
    { submit, class: "ask" },
    h("div", { class: "field grow" }, h("label", { for: "contract" }, "Contract ID"), idField),
    h("div", { class: "field" }, h("label", { for: "network" }, "Network"), networkField),
    h("button", { type: "submit" }, "Check contract"),
  ),
  h(
    "p",
    { id: "contract-help", class: "aside" },
    "Any Stellar contract works. Try ",
    example("the example vault", deployment.vault),
    " or ",
    example("the registry it asks", deployment.registry),
    ".",
  ),
  result,
);

// ------------------------------------------------------- try the refusal

interface Candidate {
  hash: string;
  action: string;
  about: string;
}

const candidates: Candidate[] = [
  {
    hash: deployment.impostor,
    action: "Install the altered code",
    about: "The line that asks a depositor to sign a withdrawal has been removed. It claims the same source and recipe as version 2.",
  },
  {
    hash: deployment.v1,
    action: "Go back to version 1",
    about: "Code the verifiers did rebuild, from its own recipe.",
  },
];

const attempt = h("div", { class: "result", "aria-live": "polite" });

async function tryIt(candidate: Candidate): Promise<void> {
  attempt.replaceChildren(waiting("Asking the network what the vault would do…"));
  try {
    const ledger = ledgers.testnet;
    const { policy } = await ledger.contract(deployment.vault);
    const [answer, code] = await Promise.all([
      ledger.tryUpgrade(deployment.vault, deployment.admin, candidate.hash),
      ledger.code(candidate.hash, policy as Policy),
    ]);
    attempt.replaceChildren(
      h(
        "article",
        { class: "sheet" },
        verdict(attemptVerdict(answer), "h3"),
        h("dl", { class: "facts" }, h("dt", {}, "Asked to run code"), h("dd", { class: "id" }, candidate.hash)),
        signatures(code, "testnet"),
      ),
    );
  } catch (error) {
    attempt.replaceChildren(trouble(message(error)));
  }
}

const refusal = h(
  "section",
  { "aria-labelledby": "refusal" },
  h("h2", { id: "refusal" }, "Try to slip altered code past the vault"),
  h(
    "p",
    {},
    "Take the place of the example vault’s admin. The testnet runs the vault’s real upgrade function as if the admin had called it, and tells you what would happen. Nothing is sent, so you can try as often as you like.",
  ),
  h(
    "div",
    { class: "choices" },
    ...candidates.map((candidate) =>
      h(
        "div",
        {},
        h("button", { type: "button", class: "quiet", click: () => void tryIt(candidate) }, candidate.action),
        h("p", { class: "aside" }, candidate.about),
      ),
    ),
  ),
  attempt,
);

// ------------------------------------------------------- why, and how

const number = (value: number) => value.toLocaleString("en");

const why = h(
  "section",
  { "aria-labelledby": "why" },
  h("h2", { id: "why" }, "Why contracts should ask"),
  h(
    "p",
    {},
    `This was counted from a public collection of mainnet’s contract code as it was on ${day(survey.date)}. `,
    `${number(survey.contracts_changed)} contracts have been seen running more than one version of their code. `,
    `${survey.contracts_changed_with_recipe === 1 ? "Only one of them" : `Only ${survey.contracts_changed_with_recipe} of them`} ever ran a version that records everything needed to rebuild it. `,
    "For the rest, nothing on the ledger let the people using the contract check the new code against its source.",
  ),
  h(
    "p",
    {},
    "Countersign lets a contract refuse. It stores whose rebuilds it trusts, and will not run new code until enough of them got the same bytes. ",
    outside(`${REPO}/blob/main/docs/mainnet-survey.md`, "How this was counted"),
    ".",
  ),
);

const how = h(
  "section",
  { class: "how", "aria-labelledby": "how" },
  h("h2", { id: "how" }, "Use it"),
  h("h3", {}, "In your contract"),
  h("p", {}, "Store a policy when the contract is created, and let the guard replace the code."),
  h(
    "pre",
    { tabindex: "0" },
    h(
      "code",
      {},
      `countersign_guard::set_policy(&env, &policy);\n\n// in upgrade(), after checking who is asking\ncountersign_guard::upgrade(&env, &new_wasm_hash);`,
    ),
  ),
  h("h3", {}, "As a verifier"),
  h("p", {}, "One command rebuilds what contracts run and what authors ask for, and records what it got."),
  h(
    "pre",
    { tabindex: "0" },
    h(
      "code",
      {},
      `stellar countersign watch --network testnet \\\n  --registry ${deployment.registry} \\\n  --contract C… --author G… --source-account me`,
    ),
  ),
  h(
    "p",
    {},
    outside(REPO, "Source, tests and the full walkthrough are on GitHub"),
    ". The contracts shown here were deployed to testnet by that walkthrough, and have not been audited.",
  ),
);

const footer = h(
  "footer",
  {},
  h(
    "p",
    {},
    "This page only reads. It asks Stellar’s public RPC servers from your browser, and has no server, wallet or tracking of its own. The vault’s last upgrade is ",
    outside(explorer("testnet", "tx", deployment.upgrade_tx), "on the testnet"),
    `, from commit ${deployment.commit.slice(0, 7)}, whose source archive has SHA-256 ${shortHash(deployment.source_sha256)}.`,
  ),
);

document
  .querySelector("#page")!
  .append(
    h("header", {}, h("a", { href: "#", class: "name" }, "Countersign"), outside(REPO, "GitHub")),
    h("main", {}, checker, refusal, why, how),
    footer,
  );

function route(): void {
  const wanted = readLink() ?? { network: "testnet" as const, id: deployment.vault };
  void show(wanted.network, wanted.id);
}
addEventListener("hashchange", route);
route();
