# syan-literal

The Rust literal types for the [`syan`](https://crates.io/crates/syan) parser: `Integer`, `Float`,
`Bool`, `Char`, `ByteChar`, `Str`, `ByteStr`, `CStr` and the raw string forms. Each one is a leaf you
put in a `#[derive(Parse)]` node.

```toml
[dependencies]
syan = "0.2"
syan-literal = "0.2"
```

- `proc_macro2` (default): every type parses from a `TokenStream` and unparses back into one.
- `serde`: `Serialize` and `Deserialize` for every type.

`Integer` also parses from the text and byte sources.
