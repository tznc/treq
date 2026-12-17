// Unit tests for the hashing and comparison helpers in _shared/crypto.ts.

import { assertEquals } from "https://deno.land/std@0.224.0/assert/mod.ts";
import { hex, hmacSha256Hex, sha256Hex, timingSafeEqual } from "../_shared/crypto.ts";

Deno.test("hex pads every byte to two lowercase digits", () => {
  assertEquals(hex(new Uint8Array([0, 15, 16, 255])), "000f10ff");
});

Deno.test("sha256Hex matches the known digest of 'abc'", async () => {
  assertEquals(await sha256Hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
});

Deno.test("hmacSha256Hex matches RFC 4231 test case 2", async () => {
  assertEquals(
    await hmacSha256Hex("Jefe", "what do ya want for nothing?"),
    "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
  );
});

Deno.test("timingSafeEqual is true only for identical strings", () => {
  assertEquals(timingSafeEqual("abc", "abc"), true);
  assertEquals(timingSafeEqual("abc", "abd"), false);
  assertEquals(timingSafeEqual("abc", "abcd"), false);
  assertEquals(timingSafeEqual("", ""), true);
});
