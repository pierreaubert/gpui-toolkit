# Unreleased

# 0.11.1

## Fixed

- Fixed acronym handling in `to_snake_case` (`XXL` -> `"xxl"`,
  `HTTPServer` -> `"http_server"`, `AutoEQ` -> `"auto_eq"`).
- Rewrote `theme_refs_in_expr` in $O(L)$ over `&str` bytes with UTF-8
  boundary and identifier checks.

## Performance

- Emitted stack array `.children([...])` instead of `vec![...]` and
  compile-time `concat!` IDs for `VStack`/`HStack` in the `layout!` macro.

# 0.11.0

# 0.10.8

## Added

- Extended `layout!` with headings (`Hd [level = "2"]`), styled text
  (`Tx.lg`, `[weight = "bold", muted]`), and stack spacing (`V[g6]`,
  `V[spacing = "lg"]`), quoting the same chains as the CLI expander.
- Added the `layout!` proc macro: compile-time layout expressions
  (`V { H { B.primary("Save") #save } }`) parsed with `syn` into the
  shared `gpui-layout-expr` AST, quoting the same element chains as
  the CLI expander, with unknown components failing the build.

## Refactored

- Normalized formatting in the `ComponentVariant` derive; no behavior
  change.

# 0.8.5

- Restored backward compatibility in the toolkit by adding a From<&Arc<Theme>> impl in the ComponentTheme derive macro

# 0.7.4

## Features

- Added `#[derive(ComponentBuilder)]` and the documented `#[derive(FormField)]`
  alias for generating component constructors and fluent setters with required
  fields, optional setters, defaults, skipped fields, and renamed setters.

## Fixes

- Required constructor fields now accept `impl Into<T>`, matching the README
  `FormField` example for ID-like fields.

# 0.6.0

## New

- Added a markdown editor as a demo for gpui-toolkit.
- Added support for missing macro fields needed by the new design / builder pattern.

## Fixes

- Fixed an animation bug that could trigger a crash.
- Various engine restart-strategy fixes carried alongside this crate's macro updates.

## Changes

- Made the themes uniform across the UI kit.
- Split the autoeq UI out of the UI Kit so the macros stay focused on generic widget generation.
- Reorganised crates to match the layout published on crates.io for easier downstream consumption.
