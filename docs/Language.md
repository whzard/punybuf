# The Punybuf Definition language

This DSL is used to create the definitions for types, out of which code is generated for various languages. It's akin to `.proto` files in Protobuf.

## The basics
```pbd
include common
```
The first thing you'd usually want to do is `include common`. The `include` statement does the same thing as its namesake in C, except it also doesn't let you include the same file twice. You may include any pbd file by just putting its path after the include statement: `include ./path/to/file.pbd`. The `common` thing is a bit special in that this file is "baked" right into the punybuf executable. It contains definitions and documentation for all the basic punybuf types.

### Structs
Let's define our first type!
```pbd
User = {
	name: String
	age: UInt
	id: U64
}
```
This is a struct, as defined by the `{}` after the equal sign. It has multiple fields, each of which takes a "child" type. In a binary representation, this struct would look like all its fields put one after the other (yes, the order matters!). Also, some of these fields have a variable size, which can't be known at compile time (`String` and `UInt`).

Let's get our user a few things they can take interest in.
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
}
```
The `Array<T>` type is **generic**, meaning it takes another type (`T`) as an argument and uses it somehow. In our case, `Array` serializes to an integer representing its length and then serializes all its items contiguously.

### Enums
Let's let pur user select their mood:
```pbd
UserMood = [
	Neutral, Happy, Sad
]
```
This type is an enum, meaning it supports selecting one of the predefined values. Internally it's represented as a simple 8-bit number. The power of Punybuf's enums comes from their associated values.
```pbd
UserMood = [
	Neutral, Happy, Sad,
	ThinkingAbout: String
]
```
If the selected enum variant is `ThinkingAbout`, then a `String` will be serialized right after the enum discriminant (number).

We can integrate our `UserMood` within our `User` like that:
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood
}
```
However, if we're not planning on using `UserMood` anywhere else, we can **inline** that type:
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood [
		Neutral, Happy, Sad,
		ThinkingAbout: String
	]
}
```
Inlining allows whoever is reading our file to not have to jump around the file while reading one type. Although the compiler won't let you use your inlined type anywhere else, inlining has no effect on the binary representation, so you can always change you mind later.

Some enums always take values:
```pbd
Cat = { ... }
Entity = [
	User: User, Cat: Cat
]
```
Writing this out like that is very awkward, and that's why we have **value-enums**:
```pbd
Entity = (
	User, Cat
)
```
Value-enums allow you to skip writing out the name of each variant and are also just syntactic sugar that, when desugared, becomes the equivalent to the code we've written above.

### Flag fields
Some fields can be represented as booleans:
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood

	is_friend: Boolean
	likes_cats: Boolean
}
```
The boolean type looks like this: `Boolean = [True, False]` and, if you remember, is represented with an 8-bit integer, like all enums are. This kind of means we're wasting a lot of space storing 2 booleans as two bytes! Instead, we may use **flag fields**!
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood

	flags: U8.{
		is_friend?
		likes_cats?
	}
}
```
When compiled to our favorite programming language, the fields `is_friend` and `likes_cats` will contain an actual boolean type, however, on the wire, they're represented with just one byte, as defined by `U8`. In place of that `U8`, you may put any other number type, that will define what how many flags you may have.

Flags may also carry optional values, that are serialized after the entire flag field. Some users have a preferred color, while others do not. Let's represent this in our type:
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood

	flags: U8.{
		is_friend?
		likes_cats?
		preferred_color?: Color {
			r: U8  g: U8  b: U8 # yes, neither semilcolons nor line breaks are required
		}
	}
}
```

Unless it's necessary, there's no point in naming the flag field, so the name may be omitted along with the colon:
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood

	# look ma, no name!
	U8.{
		is_friend?
		likes_cats?
		preferred_color?: Color {
			r: U8  g: U8  b: U8 # yes, neither semilcolons nor line breaks are required
		}
	}
}
```

This is called an anonymous flag field.

### Aliases
Sometimes, if we're using a type often (or if we want to give more meaning to a type), we might want to alias a type. Creating an alias is as simple as:
```pbd
MultipleStrings = Array<String>
```
We then may use this alias as we'd normally use a type. Some code generators may automatically resolve it for you, some won't. You may add a [`@resolve`](Attributes.md#resolve) attribute to always resolve an alias.

### Generics
If your custom type needs to take a generic argument, you may declare it like so:
```pbd
UserWith<T> = {
	user: User
	and_also: T
}
```
You may substitute `T` with any other type:
```pbd
Example = {
	example: UserWith<Cat>
	example2: UserWith<String>
	example3: UserWith<UserWith<String>>
}
```

Multiple generic parameters need to be separated by a comma. For example, this is how the common `Map<K, V>` type is declared:
```pbd
KeyPair<K, V> = {
	key: K
	value: V
}

Map<K, V> = Array<KeyPair<K, V>>

AverageMapUser = {
	map: Map<String, String>
}
```

---
This is how Punybuf types work. You may use this knowledge to serialize and deserialize things for storage or transmission. If, however, you're planning on building some kind of RPC system, you might want to consider commands.

### Commands
Commands are especially nice for bidirectional communication. Punybuf is not opinionated on what method you use to send them and is instead only focused on the data it needs to send.

```pbd
sayHello: { name: String } -> String
```
This command takes a struct-like argument. In practice, you "construct" this command like you would a struct, serialize it and send it. After the `->` we have a **return type**. When the command is done being processed by the remote peer, it sends you back a special return frame, containing, in our case, a `String`.

Some commands may fail. Actually, all commands may fail. But some can fail in predictable ways:
```pbd
sayHelloToAnyoneButJoe: { name: String } -> String ![InvalidName]
```
The bit after the `!` is exactly what it looks like, an enum! This enum represents the errors that might happen during the execution of the command. You can put associated values and use value-enums and all other fancy things, except that unlike usual enums that begin with `0`, *error-enums* begin with `1`. That's because all commands may fail, and the value `0` is reserved for an unexpected error with a string argument. You can think of all enums as being expanded from `![MyError]` to `![UnexpectedError: String, MyError]`.

Commands may also take no argument, or a single type:
```pbd
getMe: () -> User
getUserByID: U64 -> User ![InvalidID]
```

If the command doesn't need any acknowledgement and shouldn't return any errors, you can use the special type `Void` as the return type.
```pbd
pokeUserByID: U64 -> Void
```
Those commands won't return a response, but they should usually still be reliably recieved, that depends on the networking stack.

That's it. Over time though, your application will probably need to extend its protocol to support new features. Unless you can guarantee that both ends of a Punybuf RPC channel will stay up-to-date, you might need to support outdated clients. There are two ways to do this.

## Extensions
Extensions allow adding more fields to already existing structs and adding variants to already existing enums.

### Extending structs
By default, all structs are extensible. Internally, that just means they have an extra [`UInt`](./BinaryFormat.md#uint) at the end, representing the size in bytes of the extensions, so that outdated clients can skip over the unsupported extensions.

The best way of defining extensions is reusing existing [flag fields](#flag-fields). Since flags are just 1s and 0s interpreted in a special way, you can add boolean flags to the end without breaking compatibility.  
If you want to add a flag with an optional value, you can define it using the [`@extension`](Attributes.md#extension) attribute.
```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood

	U8.{
		is_friend?
		likes_cats?
		preferred_color?: Color {
			r: U8  g: U8  b: U8
		}
		likes_punybuf? # <-- here
		@extension     # <-- and here
		favorite_pets?: Array<String>
	}
}
```

Each extension is defined on an existing flag field and its presence is indicated by whether the flag is set. The data for the extension itself (`Array<String>` in our case) is defined after the extension boundary. You can read about how the binary format actually works [here](BinaryFormat.md#extensions).

Extensions on flag fields may only be defined until the flag fields are exhausted. If our flag field's type is `U8`, for example, it may only hold 8 bits and thus cannot carry more than 8 flags. If our flag field is exhausted, we can't add extensions to it.

New extensions with values (as in, not just booleans) may only be defined on the first non-exhausted flag field in a struct.

After we've exhausted all flag fields, not all hope is lost. We can still extend our struct further, by using the [`@extension_flags`](Attributes.md#extension_flags) attribute.

```pbd
User = {
	name: String
	age: UInt
	id: U64
	favorite_things: Array<String>
	current_mood: UserMood

	U8.{
		is_friend?
		likes_cats?
		preferred_color?: Color {
			r: U8  g: U8  b: U8
		}
		likes_punybuf? # <-- here
		@extension     # <-- and here
		favorite_pets?: Array<String>
		@extension
		likes_dogs?
		@extension
		likes_other_people?
		@extension
		is_happy?
	}
	# the flags field is exhausted, so we can't add anything to it anymore
	# but we have another chance:
	@extension_flags
	flags_extension: UInt.{
		friends_with: Array<String>
	}
}
```

We don't need to mark every flag on our thing as `@extension`, since we've defined an `@extension_flags` field.

Note: Flag fields can be forcefully marked as exhausted by using `@sealed` on it. You must not add any more extensions to it in later versions of the protocol, as that will break compatibility. In most cases, you won't need this.

## Extending enums
By default, enums are not extensible. To make an enum extensible, mark one of its variants as [`@default`](Attributes.md#default). This variant must not take an associated value. Then, you can add new enum variants by marking them as `@extension`.

```pbd
UserMood = [
	@default
	Neutral,
	Happy, Sad,
	ThinkingAbout: String,
	@extension
	Scared,
	@extension
	ConcernedAbout: String
]
```

To an outdated deserializer, who doesn't know about the extensions, the variants `Scared` and `ConcernedAbout` will render as `Neutral`. Note that the variant `ConcernedAbout: String` will lose its data when deserialized as `Neutral`.

## Layers
Layers are a way to break binary compatibility and get away with it. Layers are negotiated *out-of-band*. With layers, you may remove fields, change structs, enums in any way, change command IDs, change return values and errors. The downside is that to support older versions you must still handle the old commands.

To define a layer, simply put a `layer` declaration before the required commands and types:

```pbd
layer 0: # <- implicit at the beginning of every file, so useless here

@sealed # so we can't extend it anymore
CoolStruct = {
	coolField: String
}

coolCommand: {
	argument: CoolStruct
} -> Void
```

Every `include` resets the current layer to `0`. This is so you don't accidentally time-travel (don't worry, the compiler will catch it anyway), but it isn't yet implemented in the best way. TODO: ideally, every file would begin with layer 0 instead.

### Negotiating layers
Layer negotiation can be done at any level of the protocol, but must be done by you. Punybuf libraries (at least for now) don't provide any facilities to make this process less painful. It can be as simple as that:

```pbd
#[ The server sets the maximum supported layer. ]
negotiateLayer: {
	maximum_layer: UInt
} -> UInt
```

Or it can be done before the punybuf RPC even runs, such as in a URL of a websocket request.

### Evolving the protocol with layers
You'll soon find out why using [extensions](#Extensions) is preferable. :)

Layers just simplify a process of simply copying the file and changing things inside. To evolve a command, just redefine it on a new layer:

```pbd
layer 1:
coolCommand: {
	argument: CoolStruct
	additional_info: String
} -> Done ![InvalidArgument]
```

As a result, two commands will be generated: `coolCommand#0` and `coolCommand#1`. You can imitate this process yourself:
```pbd
# equivalent:
coolCommand_LAYER0: {
	argument: CoolStruct_LAYER0
} -> Void

coolCommand_LAYER1: {
	argument: CoolStruct_LAYER0
	additional_info: String
} -> Done ![InvalidArgument]
```

However, the point of layers is that they automatically track dependencies. Redefining types, on which commands and other types depend, will regenerate their definitions automatically.

So, all you need to write is this:
```pbd
layer 2:
# unseal it, why not?
CoolStruct = {
	# coolField: String <- no longer here
	evilField: Array<UInt>
}
```

And in return, a new `coolCommand` will be generated, since punybuf knows, what it depends on:
```pbd
#equivalent to:
CoolStruct_LAYER2 = {
	# coolField: String <- no longer here
	evilField: Array<UInt>
}
coolCommand_LAYER2: {
	argument: CoolStruct_LAYER2
	additional_info: String
} -> Done ![InvalidArgument]
```

In turn, layers allow us to break binary compatibility when we need it, while still both retaining support for older versions and not duplicating a huge amount of code.

We've written:
```pbd
layer 0:
@sealed # so we can't extend it anymore
CoolStruct = {
	coolField: String
}

coolCommand: {
	argument: CoolStruct
} -> Void

layer 1:
coolCommand: {
	argument: CoolStruct
	additional_info: String
} -> Done ![InvalidArgument]

layer 2:
# unseal it, why not?
CoolStruct = {
	# coolField: String <- no longer here
	evilField: Array<UInt>
}
```

And we generated equivalent code to this:
```pbd
@sealed # so we can't extend it anymore
CoolStruct_LAYER0 = {
	coolField: String
}

coolCommand_LAYER0: {
	argument: CoolStruct_LAYER0
} -> Void

coolCommand_LAYER1: {
	argument: CoolStruct_LAYER0
	additional_info: String
} -> Done ![InvalidArgument]

CoolStruct_LAYER2 = {
	# coolField: String <- no longer here
	evilField: Array<UInt>
}
coolCommand_LAYER2: {
	argument: CoolStruct_LAYER2
	additional_info: String
} -> Done ![InvalidArgument]
```

This, although saves some headache, is still really annoying, since in your actual code, you'll need to handle all three versions of the same command. There's simply no way around it if you want to break binary compatibility. So, this is why you may consider using [extensions](#extensions) for evolving your protocol.

Note that adding new commands is backwards-incompatible unless you put them on a different layer or lock them behind a capability.

### Capabilities

**TODO:1.0: capabilities**