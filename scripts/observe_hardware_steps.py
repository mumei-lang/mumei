#!/usr/bin/env python3
"""Observe register-only machine steps on this x86_64 CPU.

Reads the JSON descriptor of `mumei native-bundle recheck-machine-tv --json
--independent-semantics advisory` and writes the mumei.hardware-observation/v1
file that `--hardware-observation` replays against the independent reference.

Only the listed register/immediate instructions are assembled and run; the
checked object itself is never executed. Steps outside that list are skipped
and reported on stderr.
"""

import argparse
import json
import platform
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

SCHEMA = "mumei.hardware-observation/v1"
# The limits `--hardware-observation` accepts.
MAX_OBSERVATIONS = 4096
MAX_BYTES = 8 * 1024 * 1024
# GPR number order with %rsp left out.
REGISTERS = [
    "rax",
    "rcx",
    "rdx",
    "rbx",
    "rbp",
    "rsi",
    "rdi",
    "r8",
    "r9",
    "r10",
    "r11",
    "r12",
    "r13",
    "r14",
    "r15",
]
FLAG_BITS = {"cf": 0, "zf": 6, "sf": 7, "of": 11}
CONDITIONS = "e|ne|s|ns|l|ge|le|g|b|ae|be|a"

_REG = r"%(?:[re]?(?:ax|bx|cx|dx|si|di|bp)|[abcd]l|[sd]il|bpl|r(?:8|9|1[0-5])[bdw]?)"
_NUMBER = r"-?(?:0x[0-9a-fA-F]+|[0-9]+)"
_OPERAND = rf"(?:{_REG}|\${_NUMBER})"
_ADDRESS = rf"(?:{_NUMBER})?\((?:{_REG})?(?:,[ \t]*{_REG}(?:,[ \t]*[1248])?)?\)"

_PLAIN = re.compile(
    rf"(?:(?:mov|add|sub|and|or|xor|cmp|test|adc|sbb)[blq]|movabsq|movz[bw][lq]|movs[bw][lq]"
    rf"|movslq|cmov(?:{CONDITIONS})[lq]?) {_OPERAND},[ \t]*{_REG}"
    rf"|(?:(?:inc|dec|neg|not)[blq]|set(?:{CONDITIONS})) {_REG}"
    r"|cltd|cqto"
)
_LEA = re.compile(rf"lea[lq] {_ADDRESS},[ \t]*{_REG}")
_JCC = re.compile(rf"(j(?:{CONDITIONS})) {_NUMBER}")


def harness_body(instruction):
    """Assembly for one step, or None when it must not be run."""
    text = instruction.strip()
    branch = _JCC.fullmatch(text)
    if branch:
        return (
            f"\t{branch.group(1)} 1f\n\tmovq $0, obs_taken(%rip)\n\tjmp 2f\n"
            "1:\tmovq $1, obs_taken(%rip)\n2:\n"
        )
    if _PLAIN.fullmatch(text) or _LEA.fullmatch(text):
        return f"\t{text}\n"
    return None


def inputs(count, seed):
    """Corner values first, then seeded random states."""
    corners = [0, 1, 2**64 - 1, 2**63, 2**63 - 1, 2**32 - 1, 2**31, 0x80]
    generator = random.Random(seed)
    states = []
    for index in range(count):
        if index < len(corners):
            registers = [
                corners[(index + position * (index % 3)) % len(corners)]
                for position in range(len(REGISTERS))
            ]
        else:
            registers = [generator.getrandbits(64) for _ in REGISTERS]
        flags = {name: bool(generator.getrandbits(1)) for name in FLAG_BITS}
        if index < 2:
            flags = dict.fromkeys(FLAG_BITS, index == 1)
        states.append((registers, flags))
    return states


def assembly(bodies):
    lines = ["\t.text\n"]
    for index, body in enumerate(bodies):
        saved = ["rbx", "rbp", "r12", "r13", "r14", "r15"]
        lines.append(f"\t.globl obs_step_{index}\nobs_step_{index}:\n")
        lines += [f"\tpushq %{name}\n" for name in saved]
        lines.append("\tpushq obs_in_flags(%rip)\n\tpopfq\n")
        lines += [
            f"\tmovq obs_in+{8 * slot}(%rip), %{name}\n"
            for slot, name in enumerate(REGISTERS)
        ]
        lines.append(body)
        lines += [
            f"\tmovq %{name}, obs_out+{8 * slot}(%rip)\n"
            for slot, name in enumerate(REGISTERS)
        ]
        lines.append("\tpushfq\n\tpopq obs_out_flags(%rip)\n")
        lines += [f"\tpopq %{name}\n" for name in reversed(saved)]
        lines.append("\tret\n")
    lines.append('\t.section .note.GNU-stack,"",@progbits\n')
    return "".join(lines)


def driver(cases):
    """C program that runs each (step index, state) case and prints the result."""
    width = len(REGISTERS)
    lines = [
        "#include <stdio.h>\n",
        f"unsigned long long obs_in[{width}], obs_out[{width}];\n",
        "unsigned long long obs_in_flags, obs_out_flags, obs_taken;\n",
    ]
    steps = sorted({step for step, _ in cases})
    lines += [f"void obs_step_{step}(void);\n" for step in steps]
    lines.append(
        "struct test { void (*run)(void); unsigned long long flags, "
        f"regs[{width}]; }};\nstatic const struct test tests[] = {{\n"
    )
    for step, (registers, flags) in cases:
        word = 0x202 | sum(int(flags[name]) << bit for name, bit in FLAG_BITS.items())
        values = ", ".join(f"{value:#x}ULL" for value in registers)
        lines.append(f"{{obs_step_{step}, {word:#x}ULL, {{{values}}}}},\n")
    lines.append(
        "};\nint main(void) {\n"
        "  for (unsigned long i = 0; i < sizeof tests / sizeof *tests; i++) {\n"
        f"    for (int r = 0; r < {width}; r++) obs_in[r] = tests[i].regs[r];\n"
        "    obs_in_flags = tests[i].flags; obs_taken = 0; tests[i].run();\n"
        '    printf("%llx %llx", obs_out_flags, obs_taken);\n'
        f'    for (int r = 0; r < {width}; r++) printf(" %llx", obs_out[r]);\n'
        '    printf("\\n");\n  }\n  return 0;\n}\n'
    )
    return "".join(lines)


def state_json(registers, flags):
    return {
        "registers": {name: f"{value:#x}" for name, value in zip(REGISTERS, registers)},
        "flags": flags,
    }


def encode(document):
    """The file bytes, refusing a file the recheck would not read."""
    data = (json.dumps(document, separators=(",", ":")) + "\n").encode()
    if len(data) > MAX_BYTES:
        raise ValueError(
            f"the observation file exceeds {MAX_BYTES} bytes; lower --samples"
        )
    return data


def observe(descriptor, samples=8, seed=0, compiler="cc"):
    """Return (observation document, skipped (function, offset, instruction))."""
    digests = set()
    steps, skipped = [], []
    functions = descriptor.get("independent_semantics", {}).get("functions")
    if not functions:
        raise ValueError(
            "the descriptor has no independent_semantics report; run "
            "recheck-machine-tv with --json --independent-semantics advisory"
        )
    for function, report in sorted(functions.items()):
        view = report["exact_step_observation"]
        digests.add(view["object_sha256"])
        for step in view["observable_steps"]:
            entry = (function, step["offset"], step["instruction"])
            body = harness_body(step["instruction"])
            if body is None:
                skipped.append(entry)
            else:
                steps.append((entry, body))
    if not steps or len(digests) != 1:
        raise ValueError("the descriptor has no runnable step for exactly one object")

    if len(steps) * samples > MAX_OBSERVATIONS:
        raise ValueError(
            f"{len(steps)} steps x {samples} samples exceed {MAX_OBSERVATIONS} "
            "observations; lower --samples"
        )

    states = inputs(samples, seed)
    cases = [(index, state) for index in range(len(steps)) for state in states]
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        (work / "steps.s").write_text(assembly([body for _, body in steps]))
        (work / "driver.c").write_text(driver(cases))
        subprocess.run(
            [compiler, "-O0", "-o", "observe", "driver.c", "steps.s"],
            cwd=work,
            check=True,
        )
        output = subprocess.run(
            [str(work / "observe")],
            check=True,
            capture_output=True,
            text=True,
            timeout=60,
        ).stdout.splitlines()

    observations = []
    for (index, (registers, flags)), line in zip(cases, output, strict=True):
        (function, offset, instruction), _ = steps[index]
        out_flags, taken, *out = (int(value, 16) for value in line.split())
        observation = {
            "function": function,
            "offset": offset,
            "instruction": instruction,
            "before": state_json(registers, flags),
            "after": state_json(
                out,
                {name: bool(out_flags >> bit & 1) for name, bit in FLAG_BITS.items()},
            ),
        }
        if _JCC.fullmatch(instruction.strip()):
            observation["branch_taken"] = bool(taken)
        observations.append(observation)
    document = {
        "schema": SCHEMA,
        "object_sha256": digests.pop(),
        "observations": observations,
    }
    return document, skipped


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("descriptor", help="recheck-machine-tv JSON descriptor")
    parser.add_argument("--output", required=True, help="observation file to write")
    parser.add_argument("--samples", type=int, default=8, help="inputs per step")
    parser.add_argument("--seed", type=int, default=0)
    args = parser.parse_args()
    if platform.machine() not in ("x86_64", "AMD64") or sys.platform != "linux":
        parser.error("observations need an x86_64 Linux host")
    if args.samples < 1:
        parser.error("--samples must be positive")
    try:
        descriptor = json.loads(Path(args.descriptor).read_text())
        document, skipped = observe(descriptor, args.samples, args.seed)
        Path(args.output).write_bytes(encode(document))
    except (OSError, ValueError) as error:
        parser.error(str(error))
    for function, offset, instruction in skipped:
        print(f"skipped {function}+{offset}: {instruction}", file=sys.stderr)
    print(f"{len(document['observations'])} observations, {len(skipped)} steps skipped")


if __name__ == "__main__":
    main()
