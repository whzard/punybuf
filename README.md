# Punybuf
A binary format for encoding strongly-typed data (and RPC).

> Please note, this is not finished yet, expect bugs.

## What is this?
This is the compiler for the PunyBuf Definition language (.pbd). It takes a .pbd file, desugars it, validates it, and outputs a JSON representation that may later be used by other programs for code generation. It also supports natively generating Rust code.

Read about the **[Definition Language and general concepts](docs/Language.md)**

Read about the **[JSON Intermediate Representation](docs/Codegen.md)** (for writing codegen)

Read about the **[Binary format](docs/BinaryFormat.md)** (for writing codegen & [RPC transports](docs/BinaryFormat.md#rpc))

## How do I use this?
```sh
$ pbd ./path/to/file.pbd
```
This will spit out the JSON intermediate representation to `stdout` or put an error to `stderr`. You may then pipe (`|`) this to another program or to a file:
```sh
$ pbd ./path/to/file.pbd | pb2somelanguage -o ./out.somelanguage
$ pbd ./path/to/file.pbd > out.json
```
> "Why use JSON instead of Punybuf?"
> 
> Chicken and egg problem. Not everyone wants to write their project in Rust, and so to write a Punybuf codegen you'd need to be able to use a Punybuf codegen, which is impossible.

Since Rust is supported natively, to generate Rust code, you may use:
```sh
$ pbd ./path/to/file.pbd -o ./out.rs
```

You can also generate documentation for your definition like so:
```sh
$ pbd ./path/to/file.pbd -o ./out.html
```
You can define an HTML template with `--html:template`. This template will replace the keyword `%sidebar` with the contents of the sidebar and the keyword `%main` with the main documentation. The HTML output parses Markdown automatically. You can look into [the default template](./pbd/baked/template.html) to see what CSS classes the documentation defines.


Providing `-o` won't spit in your `stdout`.

**Usage:**
```
Usage: pbd [OPTIONS] <INPUT>

Arguments:
  <INPUT>  The .pbd definition file

Options:
  -q, --quiet                 Do not print JSON into stdout
  -l, --loud                  Do print JSON into stdout, overrides -q
  -W, --no-warn               Silence warnings
  -o, --out <OUT>             Output - only .rs, .json files supported. Implies -q. Allows multiple occurrences.
  -c, --compat <JSON>         Check binary compatibility with the previous version (json file). Aborts if they are not compatible.
  -d, --dry-run               Do not write anything to the filesystem.
      --verbose               Be verbose. Will print a lot of unnecessary things.
      --no-resolve            Skip `@resolve`-ing aliases.
      --no-docs               Do not generate doc-comments. Doesn't affect json.
      --rust:tokio            Generate async rust code for tokio. Affects only `.rs` files from --out.
      --js:import             Path or module name to import the common types from for `.js`. Default: "punybuf-common"
      --html:template <PATH>  Path to the template to be used to generate `.html` files.
  -h, --help                  Print help
  -V, --version               Print version
```

## Repository structure
- `/pbd` - CLI tool
- `/docs` - Documentation
- `/tree-sitter-pbd` - Tree sitter support
- `/lib` - Companion libraries
    - `/rust`
        - `/punybuf_common` - The rust library for the `common` crate
- `/editors` - Supported editor extensions (VSCode support is outdated)

## TODO
- Add native support for more languages
- Implement binary compatibility checks
- Document capabilities
- Finish documentation
- Support `doc`s and attributes for files
- Rust: maybe rework the API to use a `PBSerializer` / `PBDeserializer` instead of the read trait
- Rust: or allow for passing options to the serialize / deserialize methods.

[![brainmade.org](https://img.shields.io/badge/brainmade.org-000000?style=flat&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSIxZW0iIGhlaWdodD0iNzkiIHZpZXdCb3g9IjAgMCA2NyA3OSIgZmlsbD0ibm9uZSI%2BPHBhdGggZmlsbD0iI2ZmZiIgZD0iTTUyLjYxMiA3OC43ODJIMjMuMzNhMi41NTkgMi41NTkgMCAwIDEtMi41Ni0yLjU1OHYtNy42NzdoLTcuOTczYTIuNTYgMi41NiAwIDAgMS0yLjU2LTIuNTZWNTUuMzE1bC04LjgyLTQuMzk3YTIuNTU5IDIuNTU5IDAgMCAxLS45ODYtMy43MWw5LjgwNy0xNC43MTR2LTQuMzVDMTAuMjQgMTIuNTk5IDIyLjg0MyAwIDM4LjM4OCAwIDUzLjkzMiAwIDY2LjUzNCAxMi42IDY2LjUzOCAyOC4xNDNjLS42MzIgMjcuODI0LTEwLjc2IDIzLjUxNi0xMS4xOCAzNC4wNDVsLS4xODcgMTQuMDM1YTIuNTkgMi41OSAwIDAgMS0uNzUgMS44MSAyLjU1IDIuNTUgMCAwIDEtMS44MDkuNzVabS0yNi43MjMtNS4xMTdoMjQuMTY0bC4yODYtMTQuNTQyYy0uMjYzLTYuNjU2IDExLjcxNi04LjI0MyAxMS4wOC0zMC43MzQtLjM1OC0xMi43MTMtMTAuMzEzLTIzLjI3MS0yMy4wMzEtMjMuMjcxLTEyLjcxOCAwLTIzLjAyOSAxMC4zMDctMjMuMDMyIDIzLjAyNXY1LjExN2MwIC41MDYtLjE1IDEtLjQzIDEuNDJsLTguNjMgMTIuOTQxIDcuNjQ1IDMuODJhMi41NTkgMi41NTkgMCAwIDEgMS40MTUgMi4yOTF2OS42OTdoNy45NzRhMi41NTkgMi41NTkgMCAwIDEgMi41NiAyLjU1OXY3LjY3N1oiLz48cGF0aCBmaWxsPSIjZmZmIiBkPSJNNDAuMzcyIDU4LjIyMlYzOC45MzRjLjExOCAwIC4yMzcuMDE4LjM1NS4wMTggOS43NjktLjAxMiAxNy4wNS05LjAxMiAxNS4wMjItMTguNTY3YTIuMzY2IDIuMzY2IDAgMCAwLTEuODIxLTEuODIyYy04LjEwNi0xLjczLTE2LjEyMSAzLjI5Mi0xOC4wOTggMTEuMzQxLS4wMjQtLjAyNC0uMDQzLS4wNS0uMDY2LS4wNzNhMTUuMzIzIDE1LjMyMyAwIDAgMC0xNC4wNi00LjE3IDIuMzY1IDIuMzY1IDAgMCAwLTEuODIxIDEuODJjLTIuMDI4IDkuNTU1IDUuMjUyIDE4LjU1NCAxNS4wMiAxOC41NjguMjM2IDAgLjQ5Mi0uMDI4LjczOC0uMDR2MTIuMjEzaDQuNzMxWm0yLjgzOS0zMi4xNDNhMTAuNjQ2IDEwLjY0NiAwIDAgMSA4LjEyNC0zLjEwNmMuMzUgNi4zNC00Ljg4OCAxMS41NzctMTEuMjI4IDExLjIzYTEwLjU4IDEwLjU4IDAgMCAxIDMuMTA0LTguMTI0Wk0yNy40MDMgMzguMTkzYTEwLjYwNyAxMC42MDcgMCAwIDEtMy4xMTgtOC4xMjNjNi4zNDQtLjM1OCAxMS41ODcgNC44ODYgMTEuMjI4IDExLjIzLTMuMDIzLjE2OS01Ljk3My0uOTYxLTguMTEtMy4xMDdaIi8%2BPC9zdmc%2B)](https://brainmade.org/)