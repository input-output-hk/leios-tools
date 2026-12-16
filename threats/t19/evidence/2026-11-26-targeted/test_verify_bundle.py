import unittest

from verify_bundle import check_certificate_event


PARENT = "ab" * 32
VERIFIED = (
    "2026-11-26T08:53:33.008224Z  INFO net_node: T19 certificate assembled "
    "and verified before producing a certificate-suppressed RB "
    f"node_id=node-0 rb_slot=371 eb_slot=320 parent_rb_hash={PARENT} "
    "certificate_hex=8241f0 verification=Valid"
)


class CertificateEventTest(unittest.TestCase):
    def test_matching_event(self):
        check_certificate_event(VERIFIED, 371, 320, PARENT)

    def test_validity_from_another_block(self):
        other_block = VERIFIED.replace("rb_slot=371", "rb_slot=370")
        target_warning = (
            "2026-11-26T08:53:34Z  WARN net_node: T19 certificate unavailable "
            "before producing a certificate-suppressed RB "
            "node_id=node-0 rb_slot=371 eb_slot=320"
        )
        with self.assertRaises(AssertionError):
            check_certificate_event(other_block + "\n" + target_warning, 371, 320, PARENT)

    def test_exact_target_and_verdict(self):
        for field, replacement in (
            (PARENT, "cd" * 32),
            ("eb_slot=320", "eb_slot=3200"),
            ("rb_slot=371", "rb_slot=3710"),
            ("verification=Valid", "verification=Invalid"),
        ):
            with self.subTest(field=field), self.assertRaises(AssertionError):
                check_certificate_event(VERIFIED.replace(field, replacement), 371, 320, PARENT)


if __name__ == "__main__":
    unittest.main()
