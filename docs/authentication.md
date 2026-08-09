# Authentication and credential storage

Avanzarr supports TOTP and BankID. Both methods create the same cookie-backed
session. Use a separate profile for each identity.

## Store TOTP credentials

Before you begin, obtain the base32 TOTP seed for your own Avanza login. Avanzarr
does not accept an `otpauth://` URL.

1. Run the configuration command in an interactive terminal:

   ```bash
   avanzarr --profile personal auth totp configure
   ```

2. Enter the username, password, and base32 seed at the hidden prompts.

3. Verify the login:

   ```bash
   avanzarr --profile personal auth totp login
   ```

The configuration command removes the profile's previous session before it saves
new credentials. This prevents a profile from pairing one identity's credentials
with another identity's active session.

For an authenticated brokerage command, Avanzarr first validates the stored
session. If the session is missing or expired, it reads the credentials from the
OS store, generates the current six-digit TOTP code in memory, logs in, verifies
the new session, and stores it. It does not prompt again after provisioning.

## Log in with BankID

BankID always requires a person at the terminal:

```bash
avanzarr --profile personal auth bankid
```

1. Scan the terminal QR code with BankID.
2. Complete the request in BankID.
3. If Avanza returns more than one login, choose one from the numbered list.

The CLI polls the documented collection route for up to five minutes. It can
restart the QR flow once after a failed transaction. It then selects the login,
primes the trading session, verifies `loggedIn`, and stores the session.

After a successful BankID login, Avanzarr deletes any TOTP credentials stored in
that profile. This prevents unattended TOTP reauthentication from switching the
profile to a different identity. Run `auth totp configure` again if you want the
profile to use TOTP after the BankID session expires.

Avanzarr never treats BankID as a non-interactive login method.

## Inspect or remove a profile

Validate the stored session and inspect local configuration flags:

```bash
avanzarr --profile personal auth status
```

Remove both credentials and session data:

```bash
avanzarr --profile personal auth remove
```

There is no researched server logout route. `auth remove` deletes local material;
it does not revoke a server session that another client still holds.

## Storage and transport guarantees

- Credentials and serialized sessions use the OS credential store. The keyring
  service name is `dev.avanzarr.cli`.
- Avanzarr has no plaintext credential-file fallback.
- Passwords, TOTP seeds, TOTP codes, cookies, QR tokens, login paths, and security
  tokens are excluded from normal errors and debug output.
- Secret prompt buffers and decoded credential envelopes are cleared from memory
  when their wrappers are dropped. Rust and the operating system cannot guarantee
  that a secret never appears in copied process memory.
- HTTP uses the fixed `https://www.avanza.se` origin, TLS certificate validation,
  a shared cookie jar, and same-origin redirects. System HTTP proxies are disabled.
- Avanzarr adds the CSRF and authentication-session headers only from stored
  session state. The CLI has no option for arbitrary cookies or security headers.

The OS credential store can still require an unlocked desktop login or keyring.
Test retrieval in the environment where you plan to run the CLI.
