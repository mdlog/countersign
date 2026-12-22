/**
 * A verifier's signature, drawn from the bytes of its public key. The same
 * address always gives the same strokes, so a person can see at a glance that
 * two statements come from the same verifier, and that two verifiers differ.
 * It is a picture of an address and proves nothing by itself.
 */
export const WIDTH = 220;
export const HEIGHT = 56;

export function strokes(key: Uint8Array): string {
  const pick = (index: number, low: number, high: number): number => {
    const byte = key[index % key.length] ?? 0;
    return low + (byte / 255) * (high - low);
  };
  const round = (value: number) => Math.round(value * 10) / 10;
  const loops = 4 + ((key[29] ?? 0) % 4);
  const baseline = 38;
  let x = 10;
  let path = `M${round(x)} ${round(pick(0, 24, 44))}`;
  for (let loop = 0; loop < loops; loop++) {
    const at = 1 + loop * 4;
    const step = pick(at, 12, 38) * (6 / loops) * 0.9;
    // One letter stands tall at the start, and perhaps one more further on.
    const tall = loop === 0 || loop === (key[30] ?? 0) % loops;
    const reach = tall ? pick(at + 1, 22, 36) : pick(at + 1, 3, 18);
    const dip = pick(at + 2, -5, loop === (key[31] ?? 0) % loops ? 16 : 4);
    const lean = pick(at + 3, -14, 16);
    path +=
      ` C${round(x + step * 0.2 + lean)} ${round(baseline - reach)},` +
      ` ${round(x + step * 0.9 + lean)} ${round(baseline - reach * 0.9)},` +
      ` ${round(x + step * 0.55)} ${round(baseline + dip)}` +
      ` S${round(x + step * 0.8)} ${round(baseline - reach * 0.3)},` +
      ` ${round(x + step)} ${round(baseline - pick(at + 2, 0, 8))}`;
    x += step;
  }
  const tail = pick(27, -14, 10);
  path += ` q${round(pick(28, 10, 22))} ${round(tail)}, ${round(WIDTH - 12 - x)} ${round(tail / 2)}`;
  return path;
}
