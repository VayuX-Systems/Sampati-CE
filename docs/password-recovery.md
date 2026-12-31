# Admin password recovery

Community Edition has a single local admin account and **no email or
network password reset**. That is deliberate: anyone who could reset the
password over the network could take over the workspace. Recovery is
possible only for someone who already has access to the server (or
container) running Sampati and its database.

## Reset a forgotten admin password

Docker Compose install, from the directory with your compose file:

```sh
docker compose exec -it core sampati-ce reset-admin-password
```

Native install, with the same environment the server runs with (at
minimum `SAMPATI_DATABASE_PATH` pointing at the instance database):

```sh
sampati-ce reset-admin-password
```

The command prompts for the new password twice (minimum 10 characters).
The password is never taken as a command-line argument, so it does not
land in shell history or process listings, and terminal echo is turned
off while you type where the platform allows it.

For scripted recovery you can read the password from a file instead:

```sh
sampati-ce reset-admin-password --password-file /path/to/secret.txt
```

Keep that file readable only by its owner and delete it afterwards. If
more than one admin account exists, add `--email admin@example.com` to
choose which one to reset.

What the reset does:

- Sets the new password (stored Argon2id-hashed, like any password here).
- **Revokes every existing session** for that account, on every device.
  Anyone signed in with the old password is signed out immediately.
- Reactivates the admin account if it had been deactivated.
- Writes an `auth.password_reset_cli` entry to the audit log.

Then sign in normally with the new password. Changing the password from
Settings while signed in also revokes all other sessions; only the
session that made the change stays signed in.

## What this does not protect against

Server access is the keys to the workspace: someone who can run commands
in the container or read the database file can reset the password, so
protect the host, the `.env` file and database backups accordingly. If
you suspect the password leaked, reset it as above — that also kills
every session the old password may have created.

## Second factor (2FA) scope

**Community Edition does not include a second factor** (no TOTP/authenticator
app support, no email codes). This is an honest scope decision, not an
oversight: CE is a single-admin, local-first edition, and multi-user
access controls — roles, SSO/SAML/OIDC and the identity features that go
with them — live in the Enterprise Edition. In CE, your defences are a
strong, unique admin password, keeping the instance reachable only from
networks you trust (for example behind your VPN or a reverse proxy with
its own access control), and protecting server access as described
above. If you need enforced second factors for several people, that is
an Enterprise Edition requirement.
