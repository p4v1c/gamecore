One JSON file per package: every answer that is not the one of the present edition any more, and why.

```json
[
  {
    "recording": "linux/0301-audio",
    "at": ["status", "headers.allow", "body.outputs[0].name", "events", "files.config/theme.json"],
    "why": "One sentence.",
    "spec": "08 R4"
  }
]
```

The contract test fails for a difference that is not listed, and for a listed one that does not happen any more.
`"until": "<package>"` marks what waits for a package: it may come and go, and none may be left at the end.
