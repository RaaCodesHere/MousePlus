# Security policy

## Reporting a vulnerability

Please report security issues privately through GitHub's
[security advisory](https://github.com/RaaCodesHere/MousePlus/security/advisories/new)
feature. Include the affected version, reproduction steps, and impact. Do not
include personal files or credentials in a report.

## Safety design

Disk and registry scans are read-only. Cleanup is limited to explicit user
selection, a scan-root boundary, system-path protections, and a confirmation
step. Registry data is never modified.
