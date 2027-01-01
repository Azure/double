# Sign in a test user

[Microsoft Entra ID authority](README.md) / Sign in a test user

Sign a test user in to the application under test on the local sign-in page, by picking an account or typing a test password.

The picker and the password form sign test users in to your application only. Neither gives a test user access to the local operator portal. The portal's [**Directory** page](../../portal.md#directory) manages the test directory; the portal doesn't use those accounts to grant access.

## Start the sign-in

1. [Seed test data](seed.md): a tenant with an enabled user, the application with its callback, and its consent.
2. Configure the application with the sign-in authority URL from the [startup output](../../start-azure-double.md#read-startup-output), as [Connect a client](connect.md) describes. The application must send a registered callback and an S256 code challenge.
3. Start the application's [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow) in a fresh browser. Check the application and the test tenant under **LOCAL EMULATOR**.

![Local sign-in page with fictional accounts and the Use a password option](images/account-picker.png)

## Pick an account

Select an enabled test account to sign in without typing a password. The browser returns to the application, signed in. This local shortcut selects a synthetic identity. It neither verifies a password nor models how Microsoft Entra ID authenticates a person.

## Type a test password

1. Open **Use a password**.
2. Select a row (1) to fill in the test user name without signing in, or type the name in the form below the list.

   ![Password mode with a fictional account marked 1 and a blank form for manual entry](images/password-choice.png)

3. Enter only the imported test password (2). **Show** and **Hide** change its visibility.
4. Select **Sign in** to submit the form. The browser returns to the application, signed in.

**Back** (3) clears the password and returns focus to the selected row. From the list, **Back** restores one-click sign-in.

![Blank test password field marked 2 and Back marked 3 for a fictional account](images/password-entry.png)

A test that drives the form finds the fields as `#username`, `#password`, and `#submit`. The form preserves the authorization query.

## Sign in a guest

To select a B2B guest, open the sign-in at the inviting tenant's authority.

The picker lists a guest only when its `mail` matches the principal name of an enabled member in another imported tenant that verifies the address's domain, and its `@azureDouble.homeTenantId` names that tenant. The picker omits guests it can't match. At `common` and `organizations`, select the home member instead.

For a guest without a password in the inviting tenant, selecting the row fills in the home sign-in name from the guest's `mail`. For a guest with a local test password, it fills in the inviting tenant's principal name.

When the application requests `client_info=1` at authorization and redemption, picking the guest returns the home member's `uid` and the home tenant's `utid` both times. The tokens still identify the inviting tenant and its guest object, and the ID token's `idp` names the home issuer.

## What happens during sign-in

The following sequence shows confidential sign-in. The application performs its normal callback validation.

```mermaid
sequenceDiagram
    participant Browser
    participant Application
    participant Authority
    participant Directory
    Browser->>Application: Request protected page
    Application-->>Browser: Authorization redirect with state, nonce, S256
    Browser->>Authority: Request sign-in form
    Browser->>Authority: Submit synthetic user credentials
    Authority->>Directory: Read user, application, and consent
    Authority-->>Browser: Callback form with recorded code and state
    Browser->>Application: Submit callback form
    Application->>Authority: Redeem code with client authentication and verifier
    Authority->>Directory: Verify registered client credential
    alt Client credential and code bindings are valid
        Authority-->>Application: Signed tokens
        Application->>Authority: Fetch metadata and public signing keys
        Application-->>Browser: Authenticated application session
    else Credential or code binding is invalid
        Authority-->>Application: Token error without tokens
    end
```

## If the sign-in doesn't work

| What you see | What to do |
|---|---|
| No accounts | Open **Users** in the local portal.<br>Enable a test account with a user principal name, and reload the picker. |
| **Can't continue** before account selection | Compare the application's `redirect_uri` with its imported redirect URIs:<br>`web.redirectUris`, `spa.redirectUris`, or `publicClient.redirectUris`<br>Use an exact match and start sign-in again from the application. |
| The redirect URI has a fragment or an unsafe scheme | Register the callback without a fragment.<br>Use a scheme other than `javascript`, `data`, `vbscript`, or `file`. |
| The callback gets `unsupported_operation`:<br>"The delegated grant is not imported" | Import consent for the scopes the application asks for. |

![Local redirect URI error for a fictional application and tenant](images/redirect-error.png)

Azure Double shows this page to explain the [redirect URI requirement](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#request-an-authorization-code). The local authority never redirects the browser to an unregistered or unsafe address. [Authorization errors](operations.md#authorization-errors) lists every refusal and where it's delivered.
