import assert from "node:assert";
import { describe, it } from "node:test";
import { ArrayBufferSerializer, ArrayBufferDeserializer } from "../src/index.js";

const TEST_UINTS = [
	0, 32, 64, 127, 128, 129,
	16511, 16512, 16513,
	2113663, 2113664n, 2113665n,
	68721590399n, 68721590400n, 68721590401n,
	1152921573328437375n
];

describe("UInt formula", _ => {
	for (let uint of TEST_UINTS) {
		it(`should encode and decode to the same value ${uint}`, _ => {
			const ser = new ArrayBufferSerializer();
			ser.putUInt(uint);
			let buf = ser.toArrayBuffer();
			const des = new ArrayBufferDeserializer(buf);
			let gotten = des.getUInt();
			assert.strictEqual(gotten, uint, "incorrect number gotten");
			assert.strictEqual(buf.byteLength, des.getOffset(),
				`bytes remaining: ${buf.length}, offset: ${des.getOffset()}`);
		})
	}
})

const TEST_STRINGS = [
	"meow",
	"Hi",
	"Мяу",
];

describe("String", _ => {
	for (let string of TEST_STRINGS) {
		it(`should encode and decode to the same value ${string}`, _ => {
			const ser = new ArrayBufferSerializer();
			ser.putString(string);
			let buf = ser.toArrayBuffer();
			const des = new ArrayBufferDeserializer(buf);
			let gotten = des.getString();
			assert.strictEqual(string, gotten, "values don't match")
			assert.strictEqual(buf.byteLength, des.getOffset(),
				`bytes remaining: ${buf.length}, offset: ${des.getOffset()}`);
		})
	}
})