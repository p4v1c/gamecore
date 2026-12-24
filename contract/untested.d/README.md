One JSON file per package, for what no recording can hold:

```json
{
  "routes": {"POST /power/shutdown": "it would stop the PC that records; the feature test asks the fake PC"},
  "rules": {"05 R12": "only a real pad shows it: list of the real PC"}
}
```

A route is written as the recordings write it: the method, then the address **without `/api`**. `npm run check` fails for a route that answers and has neither a recording nor a line here, and for a line that names no route.
A sentence that begins with `until <package>` waits for that package: `GAMECORE_CONTRACT=strict` refuses it.
