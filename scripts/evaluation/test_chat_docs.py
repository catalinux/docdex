"""Check that the public Chat contract includes usable exact-budget examples."""
import json
from pathlib import Path
import re
import unittest


class ChatBudgetDocumentation(unittest.TestCase):
    def test_budget_request_and_error_examples(self):
        document = (Path(__file__).resolve().parents[2] / "docs/http_api.md").read_text(
            encoding="utf-8"
        )
        chat = document.split("## Chat\n", 1)[1].split("\n## ", 1)[0]
        examples = [json.loads(raw) for raw in re.findall(r"```json\s*\n(.*?)\n```", chat, re.S)]
        budget_requests = [
            example for example in examples
            if "messages" in example and "token_budget" in example.get("docdex", {})
        ]
        self.assertTrue(budget_requests, "Chat needs a complete budgeted request example")
        request = budget_requests[0]
        self.assertIn(request["messages"][0]["role"], ("user", "system"))
        self.assertTrue(request["messages"][0]["content"])
        self.assertIs(request["docdex"]["compress_results"], True)
        self.assertIs(request["docdex"]["strict"], True)
        self.assertEqual(request["docdex"]["token_budget"], 2000)
        self.assertIn(request["docdex"]["counter"], ("cl100k_base", "o200k_base"))
        for counter in ("utf8_bytes", "unicode_scalars", "cl100k_base", "o200k_base"):
            with self.subTest(counter=counter):
                self.assertIn(f"`{counter}`", chat)
        for code in ("invalid_token_budget", "unsupported_counter", "budget_too_small"):
            with self.subTest(error=code):
                self.assertIn(f"`{code}`", chat)
        errors = [example["error"] for example in examples if "error" in example]
        self.assertTrue(errors, "Chat needs a structured error response example")
        self.assertTrue(any(error.get("code") == "budget_too_small"
                            and error.get("type") == "invalid_request_error"
                            and error.get("message") for error in errors))


if __name__ == "__main__":
    unittest.main()
