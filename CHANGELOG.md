# Changelog

## Unreleased

- Preserve kernel inventory scan errors instead of silently dropping unreadable entries or treating an unreadable module directory as empty.
- Make duplicate image/config selection deterministic and compare numeric version fields naturally when selecting the newest kernel.
- Document the component as an installed-image audit tool and state its limits.
