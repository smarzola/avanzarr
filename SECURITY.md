# Security policy

Avanzarr handles brokerage credentials and sessions. Treat every change to auth,
request construction, output, and mutation classification as security-sensitive.

## Supported code

This research project supports only the current `main` branch. It does not publish
releases or prebuilt binaries. Reproduce a report against a named commit when you
can.

## Report a project vulnerability

Use GitHub's private vulnerability reporting for this repository. Include:

- the affected commit;
- the command or code path;
- the expected and observed behavior;
- a minimal reproduction that contains no real credentials, cookies, account
  identifiers, personal data, or order details; and
- the impact on the read-only boundary, credential storage, same-origin transport,
  output integrity, or secret redaction.

Do not open a public issue for an unpatched secret leak or write-boundary bypass.
Do not send secrets to the maintainers.

## Report an Avanza vulnerability

This repository cannot receive or coordinate reports about Avanza's systems. If
you find a vulnerability in Avanza, stop testing and contact Avanza through its
official security or support channel. Do not test with other people's accounts,
place orders, degrade service, or extract data to prove impact.

## Protect your local installation

- Review the source commit before you compile it.
- Use the default read-only build unless you have a specific reason to compile
  writes.
- Keep the OS credential store locked when the account is unattended.
- Run `avanzarr auth remove` before you transfer or dispose of a machine.
- Never attach keyring exports, terminal recordings of BankID QR codes, or raw HTTP
  captures from an authenticated session to an issue.
