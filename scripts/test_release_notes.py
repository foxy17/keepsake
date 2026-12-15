import unittest

from release_notes import format_notes


class ReleaseNotesTest(unittest.TestCase):
    def test_groups_changes_and_preserves_github_attribution(self):
        notes = """## What's Changed
* Add selfie search by @a in https://github.com/owner/keepsake/pull/1
* Repair selfie matches by @b in https://github.com/owner/keepsake/pull/2
* Improve selfie quality by @a in https://github.com/owner/keepsake/pull/3
* Refresh defaults by @a in https://github.com/owner/keepsake/pull/4

## New Contributors
* @b made their first contribution in https://github.com/owner/keepsake/pull/2

**Full Changelog**: https://github.com/owner/keepsake/compare/v1...v2"""
        body = format_notes("owner/keepsake", "v2", notes, lambda n: "bug" if n == "2" else "")
        self.assertEqual(body.count("## 🤳 Face search"), 1)
        self.assertIn("## 🛠️ Fixes\n\n- **Repair selfie matches** by @b in [#2]", body)
        self.assertIn("## ✨ Other changes", body)
        self.assertIn("@b made their first contribution", body)
        self.assertIn("compare/v1...v2", body)
        self.assertNotIn("What's Changed", body)

    def test_unknown_format_keeps_original_notes_and_versioned_downloads(self):
        body = format_notes("Owner/keepsake", "v1.2.3", "A direct commit", None)
        self.assertTrue(body.startswith("A direct commit"))
        self.assertIn("v1.2.3/keepsake-v1.2.3-windows-x64.exe", body)
        self.assertIn("docker pull ghcr.io/owner/keepsake:1.2.3", body)