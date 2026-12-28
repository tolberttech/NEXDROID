# Assistant and AI gateway

## Without an AI model

The assistant understands a fixed set of commands, such as *create an Android 14 phone with 4 GB RAM*, *install /path/app.apk*, *open com.example.app*, *take a screenshot*, *show logs* and *why did com.example.app crash*. Nothing leaves your computer.

## With an AI model

An AI model needs a provider key, and a key inside a desktop application can be extracted by anyone who has it. So the key lives in **nexdroid-gateway**, a small server that you or your organisation run. The desktop application only knows the gateway's address and its own access token, which it keeps in the operating system's keychain.

```sh
export OPENAI_API_KEY=...                     # stays on this server
export NEXDROID_AI_MODEL=...                  # a model that supports tool calls
export NEXDROID_GATEWAY_TOKENS="$(openssl rand -hex 24)"
nexdroid-gateway                              # listens on 127.0.0.1:8787
```

| Variable | Meaning |
|---|---|
| `OPENAI_API_KEY`, `NEXDROID_AI_MODEL` | Required |
| `OPENAI_BASE_URL` | Another service with the same Chat Completions API |
| `NEXDROID_GATEWAY_TOKENS` | Required. Comma-separated, one per user, 24 characters or more |
| `NEXDROID_GATEWAY_RPM` | Requests per minute per token |
| `NEXDROID_GATEWAY_ADDR` | Listening address |

Put a TLS reverse proxy in front of it before exposing it to a network: the application refuses plain `http` except for this computer. Then enter the address and token in **Settings → AI assistant**.

The gateway has been tested against a stand-in provider, not yet against a live AI service.

## What the assistant can do

The model never runs anything itself. It proposes a typed action, such as `install_apk {path}`; NEXDROID checks the action and its arguments, runs it, and returns the device's real result. There is no "run any command" action, on your computer or inside Android.

| Class | Examples | Behaviour |
|---|---|---|
| Read | List devices, logs, screen text, screenshots, crash reports | Runs at once |
| Act | Create or start a device, open an app, tap, type, simulate a network | Runs at once, shown in the chat |
| Confirm | Install, uninstall, clear data, run a workflow, delete a device | Waits for *Allow once*, with the exact arguments |

If an action fails, both you and the model see the failure. Approvals and refusals go to the activity record. Text from apps and logs is passed to the model marked as untrusted, but a model can still be misled by it. That is why the risky actions always ask.

**Privacy:** with a gateway set, your messages and whatever the assistant reads (app names, screen text, logs) go to the gateway and its AI provider.

## Adding a provider

Implement the `Provider` trait in `crates/nexdroid-gateway/src/main.rs`. It turns messages and tool definitions into one reply with optional tool calls. The desktop application does not change.
