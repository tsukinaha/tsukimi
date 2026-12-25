# Agent Development Guide

A file for [guiding coding agents](https://agents.md/).

# Rust

## Module Interaction

Modules must interact only through traits or pure data DTOs.

## Code Quality Constraints

Code must be written in Rust Edition 2024 style.

Code standards must be "obviously bug-free": clear structure, clear boundaries, readable error paths, and types that express intent, avoiding reliance on implicit conventions or incidentally available state. When implementing, prioritize letting data models, traits, and message types express invariants, and minimize scattered strings and temporary state.

Do not abuse `#[must_use]`.

Adding any `#[allow(dead_code)]` is not allowed.

Do not introduce any new `cargo clippy` warnings caused by this project's code, except those coming from dependencies themselves.

### Dependency Versions

Dependency versions added or modified in `Cargo.toml` must specify the full `x.y.z`, not just `x.y`. For example, use `prost = "0.14.4"`, not `prost = "0.14"`.

### Import Paths

Prefer `use`-ing the type directly and using its short name at the call site; do not write full paths like `crate::xxx::yyy::Z`. For functions, you may use the module at the function's level—for example, for `call_me()`, you can use `yyy::call_me()`, but do not write `crate::xxx::yyy::call_me()`.

- If the type **does not conflict** in the current file: import it directly and use its short name, e.g., `use foo::Bar`, then write `Bar`.
- If the type **conflicts** in the current file: disambiguate with `as`, e.g., `use foo::Message as FooMessage`.
- If no intuitive alias is available: keep one parent segment, e.g., `foo::Message`; still do not write full `crate::...` paths.

### Import Rules

Do not re-import anything that is already in the Rust Edition 2024 standard library prelude.

### Error Naming

Prefer `err` as the variable name for all error variables, unless an unresolvable conflict occurs, in which case you may rename it to `xxx_err`.

### `tracing` Field Formatting

When using `info!` / `warn!` / `error!`, for fields that can be written as `%xxx` or `?xxx`, do not write `xxx = %xxx` / `xxx = ?xxx`. For example, write `error!(%err, "open failed")`, not `error!(error = %err, "open failed")`.

### `Clone` Style

For types that implement `Clone`, call `.clone()` directly; do not write `Type::clone(&x)` forms such as `Arc::clone(&value)`.

### Test Module Imports

`#[cfg(test)] mod tests` must be placed at the end of the source file, after all production code (type definitions, `impl` blocks, constants, etc.).

In `#[cfg(test)] mod tests`, prefer `use super::*` to reuse symbols defined locally in the parent module (types, functions, `pub(crate)` items, etc.). `use crate::...` statements in the parent module are not inherited by submodules; for anything missing in `tests`, add `use crate::...` or `use std::...` directly inside `mod tests`. Do not add `pub(crate) use` or `#[cfg(test)] pub(crate) use` in the parent module just for tests.

### Function Placement

Logic should primarily be written as a method (with `self`) or associated function (without `self`) on the main target type, not as a module-level free function or attached to an unrelated type; when an external crate type cannot be `impl`-ed directly, wrap it in a local newtype first. `serde` callbacks such as `deserialize_with`, `serialize_with`, and `skip_serializing_if` are exempt.

### Type Selection

Where a finite set can be represented with an `enum`, do not use raw `String` or `int`. Fixed tag sets from external specifications (such as the `value type` field in the OpenCollection Spec) should be mapped to an `enum`.

### Async Traits (AFIT)

When defining an async trait, use a synchronous method signature returning `impl Future` on the trait side, and write `async fn` directly on concrete implementations:

```rust
pub trait Example {
    fn load(&self, id: &Id) -> impl Future<Output = Result<Item, Error>> + Send;
}

impl Example for FileExample {
    async fn load(&self, id: &Id) -> Result<Item, Error> {
        // ...
    }
}
```

Do not wrap the implementation in another forwarding `fn load(...) -> impl Future { self.load_inner(...) }`. Reusable logic should be extracted into a private `async fn` helper method and called directly by the trait implementation.

When returning `dyn Trait` or requiring object-safe async methods, you may continue to use `async-trait`.

## Comments and Inline Documentation Requirements

Add concise `///` doc comments to public traits, core data structures, and non-obvious enum variants.
Use brief comments before complex logic to explain why—for example, variable resolution order, data construction, or compatibility strategies.

## Code Formatting

All code must be formatted with `cargo fmt`.
