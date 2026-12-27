# Signing the installer

Windows warns about programs from an unknown publisher. A signature names the publisher, and lets trust
carry over from one version to the next. It does not end the SmartScreen warning at once: Microsoft says that
takes [weeks and hundreds of installs](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).

The build can sign through [SignPath Foundation](https://signpath.org), which is free for open source. It
stays off until the settings below exist. Pull requests rehearse it with a throwaway certificate.

## Before applying

- The repository needs an open source licence, as a `LICENSE` file.
- SignPath looks for proof from others that people use the program, such as reviews, articles or forum
  threads, and turns down projects without it. They can apply again later.
- Turn on two-factor sign-in for GitHub.
- The README needs a code signing policy that names SignPath Foundation, who approves releases, and what
  the program sends over the internet. Take the wording from [SignPath's terms](https://signpath.org/terms.html).

Apply at [signpath.org/apply](https://signpath.org/apply).

## After being accepted

1. In SignPath, make a project with the slug `rustysearch`, connect it to GitHub.com, and give it a signing
   policy with the slug `release-signing`.
2. Add the two artifact configurations below, with the slugs `programs` and `installer`.
3. In the GitHub repository, under Settings, Secrets and variables, Actions, add the variable
   `SIGNPATH_ORGANIZATION_ID` and the secret `SIGNPATH_API_TOKEN`.

From then on, a merge that raises the version waits for two approvals in SignPath: one for the programs
and one for the installer around them. Each can wait two and a half hours. If one runs out, run the failed
job again.

`programs`:

```xml
<artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
  <parameters>
    <parameter name="version" required="true" />
  </parameters>
  <zip-file>
    <pe-file path="rustysearch.exe" product-name="RustySearch" product-version="${version}">
      <authenticode-sign />
    </pe-file>
    <pe-file path="rustysearch-servo.exe" product-name="RustySearch" product-version="${version}">
      <authenticode-sign />
    </pe-file>
    <pe-file path="uninstall.exe" product-name="RustySearch" product-version="${version}">
      <authenticode-sign />
    </pe-file>
  </zip-file>
</artifact-configuration>
```

`installer`:

```xml
<artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
  <parameters>
    <parameter name="version" required="true" />
  </parameters>
  <zip-file>
    <pe-file path="RustySearchSetup.exe" product-name="RustySearch" product-version="${version}">
      <authenticode-sign />
    </pe-file>
  </zip-file>
</artifact-configuration>
```

The libraries in the `servo` folder come from other projects, so they are not signed as ours.
