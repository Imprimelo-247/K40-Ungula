#!/usr/bin/env python3
"""Generate USB protocol fixtures from the Python reference.

Run from the project root:

    python scripts/gen_usb_fixtures.py

The fixtures are written to crates/k40-usb/tests/fixtures/usb_cases.json and
are checked by crates/k40-usb/tests/parity.rs.
"""

import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REF = os.path.join(ROOT, "reference", "k40-whisperer")
OUT = os.path.join(ROOT, "crates", "k40-usb", "tests", "fixtures")
sys.path.insert(0, REF)

import nano_library  # noqa: E402


def packets_for(data, passes):
    """Capture the packets that K40_CLASS.send_data builds for `data`."""
    k40 = nano_library.K40_CLASS()
    sent = []
    k40.send_packet_w_error_checking = (
        lambda line, update_gui=None, stop_calc=None: sent.append(list(line))
    )
    k40.send_data(
        list(data),
        update_gui=lambda *args, **kwargs: False,
        stop_calc=[0],
        passes=passes,
        preprocess_crc=True,
        wait_for_laser=False,
    )
    return sent


def payload(count, seed):
    """EGV-like data: 'I' + letters + footer 'FNSE'."""
    body = [65 + (i * seed) % 26 for i in range(count - 5)]
    return [73] + body + [70, 78, 83, 69]


def main():
    os.makedirs(OUT, exist_ok=True)
    k40 = nano_library.K40_CLASS()
    cases = []
    for name, data, passes in [
        ("one_byte", [73], 1),
        ("exact_30", payload(30, 1), 1),
        ("exact_60", payload(60, 5), 1),
        ("hundred", payload(100, 7), 1),
        ("two_pass_61", payload(61, 11), 2),
        ("three_pass_64", payload(64, 13), 3),
    ]:
        cases.append(
            {
                "name": name,
                "passes": passes,
                "data": list(data),
                "packets": packets_for(data, passes),
            }
        )
    fixture = {
        "constants": {
            "hello": list(k40.hello),
            "unlock": list(k40.unlock),
            "home": list(k40.home),
            "estop": list(k40.estop),
        },
        "cases": cases,
    }
    with open(os.path.join(OUT, "usb_cases.json"), "w", encoding="utf-8") as f:
        json.dump(fixture, f, indent=1)
    print("fixtures written to", OUT)


if __name__ == "__main__":
    main()
