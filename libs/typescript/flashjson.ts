
declare function require(name: string): any;
const fj = require("../javascript/flashjson.js");

export type FlashValue = null | boolean | number | string | FlashValue[] | { [key: string]: FlashValue } | { value: number; unit: string };

export function parse(text: string): FlashValue {
  return fj.parse(text);
}

export function toJson(value: FlashValue): string {
  return fj.toJson(value);
}

export function encodeJsonbin(value: FlashValue, compression = 0): Uint8Array {
  return fj.encodeJsonbin(value, compression);
}

export function decodeJsonbin(bytes: Uint8Array): FlashValue {
  return fj.decodeJsonbin(bytes);
}

export function encodeJustpack(value: FlashValue): Uint8Array {
  return fj.encodeJustpack(value);
}

export function decodeJustpack(bytes: Uint8Array): FlashValue {
  return fj.decodeJustpack(bytes);
}
