"""Run the role definition tests of one released client and report their outcomes.

The acceptance check starts this runner in each client image with `--client sdk` or `--client cli`
and `--results <file>`. It judges a case as the location suite's runner does.
"""

import argparse
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent
sys.path.append(str(ROOT.parent))
from run_suite import TIMEOUT, judge, run_suite  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--client", choices=["sdk", "cli"], required=True)
    parser.add_argument("--results", required=True)
    args = parser.parse_args()
    program = f"role_definitions_{args.client}.py"
    return run_suite(ROOT, args.results, program,
                     lambda method: [sys.executable, str(ROOT / program), method], judge, TIMEOUT)


if __name__ == "__main__":
    sys.exit(main())
