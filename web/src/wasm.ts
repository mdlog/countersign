/**
 * Reading a contract's wasm: what it records about how it was built (SEP-58),
 * and whether it can replace its own code.
 *
 * The bytes come from the ledger and anyone can put bytes there, so every
 * length is checked before it is used.
 */

export interface Recipe {
  image: string;
  command: string[];
  options: string[];
  sourceSha256: string;
  sourceUri: string | null;
}

export interface WasmFacts {
  /** `null` when the wasm does not say how it was built. */
  recipe: Recipe | null;
  /** Whether the code asks the network for a way to replace itself. */
  canReplaceItself: boolean;
}

class Reader {
  at = 0;
  constructor(readonly bytes: Uint8Array) {}

  get done(): boolean {
    return this.at >= this.bytes.length;
  }

  take(length: number): Uint8Array {
    if (length > this.bytes.length - this.at) throw new Error("the wasm is cut short");
    const part = this.bytes.subarray(this.at, this.at + length);
    this.at += length;
    return part;
  }

  byte(): number {
    return this.take(1)[0]!;
  }

  /** An unsigned LEB128 number of at most 32 bits. */
  number(): number {
    let value = 0;
    for (let shift = 0; shift < 35; shift += 7) {
      const byte = this.byte();
      value += (byte & 0x7f) * 2 ** shift;
      if (byte < 0x80) return value;
    }
    throw new Error("the wasm has a number that is too long");
  }

  name(): string {
    return new TextDecoder().decode(this.take(this.number()));
  }
}

const CUSTOM = 0;
const IMPORTS = 2;
/** `update_current_contract_wasm` and `update_current_contract_executable_ref`. */
const REPLACES_ITSELF = new Set(["l.6", "l.j"]);

function readImports(section: Reader): string[] {
  const names: string[] = [];
  for (let left = section.number(); left > 0; left--) {
    names.push(`${section.name()}.${section.name()}`);
    const kind = section.byte();
    if (kind === 0) section.number(); // a function, by its type
    else return names; // contracts import functions only
  }
  return names;
}

function readMeta(data: Uint8Array): [string, string][] {
  const entries: [string, string][] = [];
  // The section is a run of entries: a tag, then two XDR strings.
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  let at = 0;
  const text = (): string => {
    const length = view.getUint32(at);
    const value = new TextDecoder().decode(new Reader(data.subarray(at + 4)).take(length));
    at += 4 + Math.ceil(length / 4) * 4;
    return value;
  };
  while (at + 12 <= data.length) {
    if (view.getUint32(at) !== 0) break; // only version 0 is known
    at += 4;
    entries.push([text(), text()]);
  }
  return entries;
}

export function readWasm(wasm: Uint8Array): WasmFacts {
  const reader = new Reader(wasm);
  if (new TextDecoder().decode(reader.take(4)) !== "\0asm") throw new Error("this is not wasm");
  reader.take(4);
  const imports: string[] = [];
  const meta: [string, string][] = [];
  while (!reader.done) {
    const id = reader.byte();
    const section = new Reader(reader.take(reader.number()));
    if (id === IMPORTS) imports.push(...readImports(section));
    if (id === CUSTOM && section.name() === "contractmetav0") {
      meta.push(...readMeta(section.bytes.subarray(section.at)));
    }
  }
  return {
    recipe: readRecipe(meta),
    canReplaceItself: imports.some((name) => REPLACES_ITSELF.has(name)),
  };
}

function readRecipe(meta: [string, string][]): Recipe | null {
  const all = (key: string) => meta.filter(([name]) => name === key).map(([, value]) => value);
  const [image, sourceSha256] = [all("bldimg")[0], all("source_sha256")[0]];
  if (!image || !sourceSha256) return null;
  return {
    image,
    command: all("bldarg"),
    options: all("bldopt"),
    sourceSha256,
    sourceUri: all("source_uri")[0] ?? null,
  };
}

/** Lower-case hex. */
export const hex = (bytes: Uint8Array): string =>
  Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

export const unhex = (text: string): Uint8Array =>
  Uint8Array.from(text.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));

