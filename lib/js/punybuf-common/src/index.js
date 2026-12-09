export class ArrayBufferNotResizable extends RangeError {
	constructor(s) {
		super(s)
	}
}

export class ArrayBufferSerializer {
	static encoder = new TextEncoder("utf-8");

	maxArraySize;
	maxBytesSize;
	resizable;

	done = false;

	view;
	offset;

	/** Create a new `ArrayBufferSerializer`.
	 *
	 * Setting `buffer` in the options does not guarantee that the
	 * final buffer will be the same object, unless `resizable` is
	 * `false`.
	 *
	 * If `buffer.maxByteLength` is set, the buffer is resized using
	 * the `ArrayBuffer.resize` method until the `maxByteLength` is
	 * reached. Afterwards, the buffer is recreated with the old
	 * contents copied.
	 *
	 * Setting `resizable` to `false` will make any modification
	 * that would cause the buffer to grow to throw an error.
	 */
	constructor({
		maxArraySize = 1000000, maxBytesSize = 4294967296,
		resizable = true, buffer, initialOffset = 0,
	} = {}) {
		if (!buffer)
			buffer = new ArrayBuffer(0, { maxByteLength: 256 });
		this.resizable = resizable;
		this.maxArraySize = maxArraySize;
		this.maxBytesSize = maxBytesSize;
		this.view = new DataView(buffer);
		this.offset = initialOffset;
	}

	reserve(moreBytes) {
		this.resize(this.offset + moreBytes)
	}

	resize(len) {
		if (this.done) {
			if (!this.resizable) {
				throw new ArrayBufferNotResizable(
					"finish() was already called and ArrayBufferSerializer is not resizable"
				);
			}
			buffer = new ArrayBuffer(len, { maxByteLength: Math.max(256, len) });
			this.view = new DataView(buffer);
			return;
		}
		if (this.view.buffer.byteLength >= len) return;
		if (this.view.buffer.resizable && this.view.buffer.maxByteLength >= len) {
			this.view.buffer.resize(len);
			return;
		}
		if (!this.resizable) {
			throw new ArrayBufferNotResizable("ArrayBufferSerializer is not resizable");
		}
		let oldBuffer = this.view.buffer;
		let newBuffer = new ArrayBuffer(Math.max(len, Math.floor(oldBuffer.byteLength * 2)));
		(new Uint8Array(newBuffer)).set(new Uint8Array(oldBuffer));
		this.view = new DataView(newBuffer);
	}

	putU8(val) {
		this.reserve(1);
		this.view.setUint8(this.offset, Number(val));
		this.offset += 1;
	}

	putU16(val) {
		this.reserve(2);
		this.view.setUint16(this.offset, Number(val));
		this.offset += 2;
	}

	putU32(val) {
		this.reserve(4);
		this.view.setUint32(this.offset, Number(val));
		this.offset += 4;
	}

	putI32(val) {
		this.reserve(4);
		this.view.setInt32(this.offset, Number(val));
		this.offset += 4;
	}

	putU64(val) {
		this.reserve(8);
		this.view.setBigUint64(this.offset, BigInt(val));
		this.offset += 8;
	}

	putI64(val) {
		this.reserve(8);
		this.view.setBigInt64(this.offset, BigInt(val));
		this.offset += 8;
	}

	putF32(val) {
		this.reserve(4);
		this.view.setFloat32(this.offset, val);
		this.offset += 4;
	}

	putF64(val) {
		this.reserve(8);
		this.view.setFloat64(this.offset, val);
		this.offset += 8;
	}

	putUInt(val) {
		if (val > Number.MAX_SAFE_INTEGER) {
			if (typeof val != 'bigint')
				throw new RangeError(
					`The number ${val} must be converted to BigInt`
				);
		} else if (val >= 2113664) {
			val = BigInt(val)
		} else {
			val = Number(val)
		}
		if (val < 128) {
			// 0xxxxxxx
			this.putU8(val);
		} else if (val < 16512) {
			// 10xxxxxxx xxxxxxxx
			val -= 128;
			val |= (0b10000000 << 8);
			this.putU16(val);
		} else if (val < 2113664) {
			// 110xxxxxx x*16
			val -= 16512;
			this.reserve(1 + 2);
			this.putU8((val >> 16) | 0b11000000);
			this.putU16(val & ((1 << 16) - 1));
		} else if (val < 68721590400) {
			// 1110xxxxx x*32
			val -= 2113664n;
			this.reserve(1 + 4);
			this.putU8((val >> 32n) | 0b11100000n);
			this.putU32(val & ((1n << 32n) - 1n));
		} else if (val <= 1152921573328437375n) {
			// 1111xxxxx x*(64-8)
			val -= 68721590400n;
			val |= (0b11110000n << (64n - 8n));
			this.putU64(val);
		} else {
			throw new RangeError(
				`The number ${val} is too large to be serialized as a UInt.`
			);
		}
	}

	putArray(array, each) {
		this.putUInt(array.length);
		let self = this;
		array.forEach(el => each(el, self));
	}

	putNothing() {}

	putBytes(buf) {
		let u8array = buf instanceof Uint8Array ? buf : new Uint8Array(buf);
		this.putUInt(u8array.byteLength);
		this.reserve(u8array.byteLength);
		let selfArray = new Uint8Array(this.view.buffer);
		selfArray.set(u8array, this.offset);
		this.offset += buf.byteLength;
	}

	putString(str) {
		str = String(str);
		let buf = ArrayBufferSerializer.encoder.encode(str);
		this.putBytes(buf);
	}

	putBoolean(bool) {
		this.putU8(bool ? 1 : 0);
	}

	putNone() {
		this.putU8(0);
	}

	putSome(ser) {
		this.putU8(1);
		ser(this);
	}

	/** Get the internal `DataView` of the serializer.
	 * @returns {DataView} The internal `DataView`. Note that this view's buffer might
		* be bigger in size than expected. In order to avoid having zeros at the end,
		* limit it at the offset (`getOffset`), or use `toArrayBuffer`.
	 */
	getDataView() {
		return this.view;
	}

	/** Get the offset into the internal buffer.
	 * @returns {number} The offset into the buffer. After the serialization is done,
		* the offset will be exactly the amount of bytes written to the buffer.
	 */
	getOffset() {
		return this.offset;
	}

	/** Get the buffer. If done using this object, use `finish`
	 * @returns {ArrayBuffer} The buffer, which is always the minimum size for
		* the serialized object.
		* There is no guarantee that calling this method on
		* the same object twice will return the same
		* `ArrayBuffer` object, but they will have identical contents.
		* Modifying the returned `ArrayBuffer` is an unsupported operation and
		* might influence this serializer.
	 */
	toArrayBuffer() {
		let b = this.view.buffer;
		if (this.offset != b.byteLength) {
			// We have overextended the buffer, now we need to shrink it back.
			return b.slice(0, this.offset);
		}
		return b;
	}

	clear() {
		this.done = true;
		this.view = null;
		this.offset = 0;
	}

	/** Clear the serializer and return the serialized `ArrayBuffer`.
	 *
	 * If `this.resizable` is `false`, this object may not be reused after calling
	 * this method.
	 * @returns {ArrayBuffer} The buffer, that always has the correct length.
	 */
	finish() {
		let ab = this.toArrayBuffer();
		this.clear();
		return ab;
	}
}

export class ArrayBufferDeserializer {
	static decoder = new TextDecoder("utf-8");

	maxArraySize;
	maxBytesSize;

	view;
	offset;
	constructor(buffer, { maxArraySize = 1000000, maxBytesSize = 4294967296, initialOffset = 0 } = {}) {
		this.maxArraySize = maxArraySize;
		this.maxBytesSize = maxBytesSize;
		this.view = new DataView(buffer);
		this.offset = initialOffset;
	}

	getU8() {
		let val = this.view.getUint8(this.offset);
		this.offset += 1;
		return val;
	}

	getU16() {
		let val = this.view.getUint16(this.offset);
		this.offset += 2;
		return val;
	}

	getU32() {
		let val = this.view.getUint32(this.offset);
		this.offset += 4;
		return val;
	}

	getI32() {
		let val = this.view.getInt32(this.offset);
		this.offset += 4;
		return val;
	}

	getU64() {
		let val = this.view.getBigUint64(this.offset);
		this.offset += 8;
		return val;
	}

	getI64() {
		let val = this.view.getBigInt64(this.offset);
		this.offset += 8;
		return val;
	}

	getF32() {
		let val = this.view.getFloat32(this.offset);
		this.offset += 4;
		return val;
	}

	getF64() {
		let val = this.view.getFloat64(this.offset);
		this.offset += 8;
		return val;
	}

	getUInt() {
		let byte = this.getU8();
		if ((byte >> 7) == 0) {
			return BigInt(byte);
		} else if ((byte & 0b01_000000) == 0) {
			// 10xxxxxx
			byte &= 0b00_111111;
			let num = (byte << 8) | (this.getU8());
			return BigInt(num + 128);
		} else if ((byte & 0b001_00000) == 0) {
			// 110xxxxx
			byte &= 0b000_11111;
			let num = (byte << 16) | (this.getU16());
			return BigInt(num + 16512);
		} else if ((byte & 0b0001_0000) == 0) {
			// 1110xxxx
			byte &= 0b0000_1111;
			byte = BigInt(byte);
			let num = (byte << 32n) | BigInt(this.getU32());
			return num + 2113664n;
		} else {
			// 1111xxxx
			byte &= 0b0000_1111;
			byte = BigInt(byte);
			let num = (byte << 56n)
				| (BigInt(this.getU32()) << 24n)
				| (BigInt(this.getU16()) << 8n)
				| (BigInt(this.getU8()));
			return num + 68721590400n;
		}
	}

	getArray(each) {
		let len = Number(this.getUInt());
		let array = new Array(len);
		for (let i = 0; i < len; i++) {
			array[i] = each(this, i)
		}
		return array;
	}

	getNothing() {}

	getBytes() {
		let len = Number(this.getUInt());
		let buf = new Uint8Array(this.view.buffer, this.offset, len);
		this.offset += len;
		return buf;
	}

	skipBytes() {
		let len = Number(this.getUInt());
		this.offset += len;
	}

	getString() {
		let buf = this.getBytes();
		return ArrayBufferDeserializer.decoder.decode(buf);
	}

	getBoolean() {
		this.getU8() != 1;
	}

	getOption(then) {
		let u8 = this.getU8();
		if (u8 == 1)
			return then(this);
		return null;
	}

	getDataView() {
		return this.view;
	}
	
	getOffset() {
		return this.offset;
	}
}

export class PBType {
	constructor() {
		if (new.target == PBType)
			throw new TypeError("PBType() is not constructable");
	}
	serialize() {
		throw new TypeError("PBType() is not serializable");
	}
	static deserialize() {
		throw new TypeError("PBType() is not deserializable");
	}
	get() {
		return null;
	}
	static from(v) {
		if (v instanceof this) return v;
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`);
	}
}

export function generic(fun) {
	return { from: fun, deserialize: fun }
}

export const IDENTITY = { from: x => x, deserialize: x => x }

export class UInt extends PBType {
	constructor(n) {
		super();
		this.n = BigInt(n);
	}
	serialize(ser) {
		ser.putUInt(this.n)
	}
	static deserialize(des) {
		return new this(des.getUInt());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class U8 extends PBType {
	constructor(n) {
		super();
		this.n = Number(n);
	}
	serialize(ser) {
		ser.putU8(this.n)
	}
	static deserialize(des) {
		return new this(des.getU8());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class U16 extends PBType {
	constructor(n) {
		super();
		this.n = Number(n);
	}
	serialize(ser) {
		ser.putU16(this.n)
	}
	static deserialize(des) {
		return new this(des.getU16());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class U32 extends PBType {
	constructor(n) {
		super();
		this.n = Number(n);
	}
	serialize(ser) {
		ser.putU32(this.n)
	}
	static deserialize(des) {
		return new this(des.getU32());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class I32 extends PBType {
	constructor(n) {
		super();
		this.n = Number(n);
	}
	serialize(ser) {
		ser.putI32(this.n)
	}
	static deserialize(des) {
		return new this(des.getI32());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class U64 extends PBType {
	constructor(n) {
		super();
		this.n = BigInt(n);
	}
	serialize(ser) {
		ser.putU64(this.n)
	}
	static deserialize(des) {
		return new this(des.getU64());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class I64 extends PBType {
	constructor(n) {
		super();
		this.n = BigInt(n);
	}
	serialize(ser) {
		ser.putI64(this.n)
	}
	static deserialize(des) {
		return new this(des.getI64());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class F32 extends PBType {
	constructor(n) {
		super();
		this.n = Number(n);
	}
	serialize(ser) {
		ser.putF32(this.n)
	}
	static deserialize(des) {
		return new this(des.getF32());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class F64 extends PBType {
	constructor(n) {
		super();
		this.n = Number(n);
	}
	serialize(ser) {
		ser.putF64(this.n)
	}
	static deserialize(des) {
		return new this(des.getF64());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "number" || typeof v == "bigint") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class PBString extends PBType {
	constructor(n) {
		super();
		this.n = n;
	}
	serialize(ser) {
		ser.putString(this.n)
	}
	static deserialize(des) {
		return new this(des.getString());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (typeof v == "string") return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class PBBytes extends PBType {
	constructor(n) {
		super();
		this.n = n;
	}
	serialize(ser) {
		ser.putBytes(this.n)
	}
	static deserialize(des) {
		return new this(des.getBytes());
	}
	get() {
		return this.n;
	}
	static from(v) {
		if (v instanceof this) return v;
		if (v instanceof Uint8Array || v instanceof ArrayBuffer) return new this(v);
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class PBArray extends PBType {
	constructor(n) {
		super();
		this.n = n;
	}
	serialize(ser) {
		ser.putArray(this.n, el => el.serialize(ser))
	}
	static deserialize(des, T) {
		return new this(des.getArray(_ => T.deserialize(des)));
	}
	get() {
		return this.n.map(v => v.get());
	}
	static from(v, T) {
		if (v instanceof this) return v;
		if (Array.isArray(v)) return new this(v.map(inner => T.from(inner)));
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

export class Optional extends PBType {
	constructor(n) {
		super();
		this.n = n;
	}
	serialize(ser) {
		if (this.n != undefined) {
			ser.putSome(el => el.serialize(ser))
		} else {
			ser.putNone()
		}
	}
	static deserialize(des, T) {
		return new this(des.getOption(_ => T.deserialize(des)));
	}
	get() {
		if (this.n == undefined) {
			return undefined;
		}
		return this.n.get();
	}
}

export class Done extends PBType {
	constructor(_) {
		super();
	}
	serialize(_) {}
	static deserialize(_) {
		return new Done();
	}
}

export class PBBoolean extends PBType {
	static True = class extends PBBoolean {
		static discriminant = 0;
		constructor() {
			super();
		}
		serialize(ser) {
			ser.putU8(0);
		}
		static deserialize(des) {
			return new this();
		}
	};
	static False = class extends PBBoolean {
		static discriminant = 1;
		constructor() {
			super();
		}
		serialize(ser) {
			ser.putU8(1);
		}
		static deserialize(des) {
			return new this();
		}
	};

	constructor() {
		super();
		if (new.target == PBBoolean)
			throw new TypeError("Enum class is not constructable");
	}
	serialize() {
		throw new TypeError("Enum class is not serializable");
	}
	static deserialize(des) {
		let discriminant = des.getU8();
		switch (discriminant) {
			case 0: {
				return new PBBoolean.True();
			};
			case 1: {
				return new PBBoolean.False();
			};
			default: {
				throw new RangeError("Invalid discriminant; enum is not extensible")
			};
		}
	}
	get() {
		if (this instanceof PBBoolean.True) return true;
		if (this instanceof PBBoolean.False) return false;
		throw new TypeError(`Boolean is neither True nor False`)
	}
	static from(v) {
		if (v instanceof this) return v;
		if (v === true) return new PBBoolean.True();
		if (v === false) return new PBBoolean.False();
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}

// Important: this is an alias, so you might need to use
// the boxing values instead of providing them directly
export class PBMap extends PBArray {
	constructor(...things) {
		super(...things);
	}
	static deserialize(des, K, V) {
		return Object.setPrototypeOf(
			PBArray.deserialize(des, generic(des => KeyPair.deserialize(des, K, V))),
			PBMap.prototype
		);
	}
	static from(v, K = IDENTITY, V = IDENTITY) {
		if (v instanceof this) return v;
		if (Array.isArray(v)) return new this(v.map(inner => KeyPair.from(inner)));
		if (v instanceof Map) {
			let array = [];
			v.forEach((key, value) => {
				array.push(KeyPair.from({ key, value }, K, V));
			})
			return new this(array)
		}
		throw new TypeError(`Cannot construct ${this.name} from ${typeof v}`)
	}
}
export class KeyPair extends PBType {
	constructor(obj) {
		super();
		this.key = obj.key;
		this.value = obj.value;
	}

	serialize(ser) {
		this.key.serialize(ser);
		this.value.serialize(ser);
	}

	static deserialize(des, K, V) {
		let field_key = K.deserialize(des);
		let field_value = V.deserialize(des);
		return new KeyPair({
			key: field_key,
			value: field_value,
		});
	}
	get() {
		return {
			key: this.key.get(),
			value: this.value.get()
		}
	}
	static from(v, K = IDENTITY, V = IDENTITY) {
		return new this({
			key: K.from(v.key),
			value: V.from(v.value)
		})
	}
}