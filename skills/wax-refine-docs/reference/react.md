# React: JSDoc/TSDoc that Wax extracts

Golden example: [`examples/react/AcmeButton.tsx`](../examples/react/AcmeButton.tsx)
and the registry details Wax extracts from it in
[`AcmeButton.expected.json`](../examples/react/AcmeButton.expected.json).

## Which exports are registered

Wax registers exported function components: `export function`,
`export const X = (...) =>`, named re-exports of local functions, and
`memo`/`forwardRef` wrappers around them. The `package` is the `name` from the
nearest `package.json` above the discovery root.

## Component JSDoc shape

Put a `/** ... */` block directly before the exported declaration.

````tsx
/**
 * Triggers the main action on a screen or dialog.
 *
 * Use one primary `AcmeButton` per surface and pair it with a secondary
 * variant for alternative actions.
 *
 * @guidance Use at most one primary
 *   button per surface.
 * @example
 * ```tsx
 * <AcmeButton label="Save" onClick={save} />
 * ```
 */
export function AcmeButton({ label, onClick, variant = 'primary' }: AcmeButtonProps) {
````

| JSDoc | Registry fact | Notes |
|-------|---------------|-------|
| Body text | `documentation` | Blank lines are dropped. |
| `@guidance text` | `best_practices[]` | A leading `- ` is stripped. Consecutive lines in the block are joined with spaces. |
| `@example` and the lines after it | example attachment | The example runs until the next tag outside a fence. Wax trims leading whitespace, strips fence lines, and concatenates multiple examples. |
| `@deprecated text` | `deprecation.message` | |

Wax skips other tags (`@param`, `@remarks`, `@see`, `@returns`, ...) and their
continuation lines. A new tag, blank line, or fence ends a guidance or ignored
tag block. Write remarks as plain body text to include them in `documentation`.

## Prop docs live on the props type

Wax does **not** read `@param props.label` on the component. It reads the
JSDoc on each member of the props type:

```tsx
export interface AcmeButtonProps {
  /** Visible label. Keep it to a short verb phrase such as "Save". */
  label: string;
  /** Visual emphasis for the action. */
  variant?: 'primary' | 'secondary';
}
```

Wax chooses the props source in this order:

1. A type annotation on the component's first parameter, when it is:

- a local `interface`,
- a local `type X = { ... }` object literal,
- an inline object type,
- an intersection written inline or in a local type alias, or
- a definition-object reference such as `Shape<typeof defs>`, directly or through a local type alias.
2. The second type argument to a proven React `forwardRef<E, P>(...)` call.
3. A component variable's `React.FC<P>`, `FC<P>`,
   `React.FunctionComponent<P>`, or `FunctionComponent<P>` annotation from a
   proven React import. For memoized components, the exported component's
   annotation takes precedence over an annotation on its wrapped local
   component.

The parameter annotation takes precedence over wrapper generics and component
annotations. Wrapper generics and component annotations are fallbacks when the
component has no supported parameter type annotation.

Other props shapes yield these facts.

| Props shape | Result |
|-------------|--------|
| `interface X extends Y` | Wax adds resolved definition-object props and keeps the interface's own declarations for overlapping names. When an inherited base requires type resolution, Wax records an inherits gap and clears `type_kind`/`allowed_values` from the interface's own members. |
| Intersection (`A & B` or `type X = A & B`) | Wax combines inline objects, local props definitions, definition objects, and supported `VariantProps` members in source order. A later member replaces duplicate props in their original position. Each unresolved member gets a field gap. |
| `X<typeof defs>` | Wax reads constant objects with string-literal `type` fields on their entries, regardless of the helper type's name. Relative imports within the discovery roots can supply definitions, spreads, and enum value arrays. Unresolved entries and spreads produce gaps. Comments on definition entries do not supply prop descriptions. |
| Imported props type | One opaque parameter with no member facts. |
| No supported props type annotation | No parameters, and a field gap is recorded. This applies only when none of the parameter, `forwardRef` generic, or component annotation sources above provides a supported props shape. |

Per-prop facts:

- `required` is false for `?` members and variants from `cva` or `tv`.
  A definition entry with `required: true` marks the prop required unless the
  component supplies a destructuring default.
- `default` comes from **destructuring defaults** (`variant = 'primary'`).
  `defaultProps` and `@default` tags are not read.
  For `cva` and `tv` variants, Wax uses the literal in `defaultVariants`
  when the prop has no destructuring default.
  Definition entries supply their literal `default` when the prop has no
  destructuring default.
- `type_kind`:
  - `string`, `number`, `boolean`: the matching keyword types
  - `function`: function types
  - `collection`: arrays and tuples
  - `object`: `object` and inline object literals
  - `enum` with `allowed_values` is extracted from inline literal unions and
    top-level literal-union aliases and TypeScript enums in the same file.
    A named relative import can also resolve an exported alias or enum in
    the discovery roots, including renamed imports and one named re-export.
    For example, `import type { ButtonVariant } from './types'` can resolve
    `export type ButtonVariant = 'primary' | 'secondary'`.
  - A `VariantProps<typeof styles>` intersection member can resolve a
    same-file top-level `const` initialized with `cva(base, config)` or
    `tv(config)`. Wax recognizes the named imports (including aliases) from
    `class-variance-authority` and `tailwind-variants`. Literal variant keys
    supply ordered enum values. Variants whose keys are all `true` or `false`
    become boolean props. Put JSDoc on the variant property to document the
    prop. Spread entries, computed keys, and unsupported variant objects
    produce field gaps.
- String union members are decoded, so `'primary' | "secondary"` yields
  `["primary", "secondary"]`. Numeric, boolean, and bigint members keep their
  source spelling. TypeScript enums contribute member names, so
  `enum Variant { Primary = 'primary', Secondary = 'secondary' }` yields
  `["Primary", "Secondary"]`.
- Imports from bare packages, outside the discovery roots, or from files
  with parse errors keep their opaque type and `package` metadata. Other
  relative imports within the roots omit `package`.
- Unresolved types, unions with non-literal members such as `undefined`, and
  unions containing template literal types with substitutions or empty string
  values have no enum facts. Use `?` for optional props.

## Structural fixes (each needs approval)

| Symptom | Fix that keeps the API | Notes |
|---------|-------------------------------|-------|
| Defaults are set inside the body or through `defaultProps` | Move them into the destructured parameter defaults | Behavior stays the same when the value is used only through the destructured name. |
| Props `extends` native element attributes | Usually keep it and accept the gap | Descriptions on the component's own members are still extracted. Do not reshape public props types for Wax alone. |
| Docs written as component `@param` tags | Move each description onto the matching props member | Doc-only change. |
