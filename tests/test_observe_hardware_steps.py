import importlib.util
from pathlib import Path

import pytest

SPEC = importlib.util.spec_from_file_location(
    "observe_hardware_steps",
    Path(__file__).resolve().parents[1] / "scripts" / "observe_hardware_steps.py",
)
observe = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(observe)


@pytest.mark.parametrize(
    "instruction",
    [
        "movq %rdi, %rax",
        "movabsq $-1, %r15",
        "movzbl %sil, %eax",
        "addq $0x10, %rax",
        "sbbl %esi, %eax",
        "negq %r8",
        "sete %al",
        "cmovlq %rdx, %rcx",
        "cqto",
        "leaq 8(%rdi,%rsi,4), %rcx",
        "je 12",
    ],
)
def test_register_only_instructions_are_runnable(instruction):
    assert observe.harness_body(instruction) is not None


@pytest.mark.parametrize(
    "instruction",
    [
        "movq (%rdi), %rax",
        "movq %rax, (%rdi)",
        "addq 8(%rsi), %rax",
        "movq %rsp, %rax",
        "movl %esp, %eax",
        "movq %rax, %rsp",
        "leaq 8(%rsp), %rax",
        "leaq 8(%rip), %rax",
        "pushq %rax",
        "popq %rax",
        "callq 0",
        "retq",
        "jmp 0",
        "jmpq *%rax",
        "idivq %rsi",
        "syscall",
        "int3",
        "ud2",
        "movq %rdi, %rax; syscall",
        "movq %rdi, %rax\nsyscall",
        "movq $sym, %rax",
        "movq %rdi,\n%rax",
        "leaq (%rdi,\n%rsi), %rax",
        '.incbin "/etc/passwd"',
        "",
    ],
)
def test_other_text_is_never_assembled(instruction):
    assert observe.harness_body(instruction) is None


def test_descriptor_without_a_runnable_step_is_rejected():
    descriptor = {
        "independent_semantics": {
            "functions": {
                "f": {
                    "exact_step_observation": {
                        "object_sha256": "0" * 64,
                        "observable_steps": [{"offset": 0, "instruction": "syscall"}],
                    }
                }
            }
        }
    }
    with pytest.raises(ValueError):
        observe.observe(descriptor)


def descriptor_with(instruction, steps):
    observable = [{"offset": i, "instruction": instruction} for i in range(steps)]
    view = {"object_sha256": "0" * 64, "observable_steps": observable}
    functions = {"f": {"exact_step_observation": view}}
    return {"independent_semantics": {"functions": functions}}


def test_more_observations_than_the_recheck_accepts_are_not_recorded():
    with pytest.raises(ValueError, match="lower --samples"):
        observe.observe(descriptor_with("cqto", 513), samples=8)


def test_a_file_the_recheck_would_not_read_is_not_written():
    document = {"function": ""}
    padding = observe.MAX_BYTES - len(observe.encode(document))
    assert len(observe.encode({"function": "f" * padding})) == observe.MAX_BYTES
    with pytest.raises(ValueError, match="lower --samples"):
        observe.encode({"function": "f" * (padding + 1)})


@pytest.mark.parametrize("descriptor", [{}, {"independent_semantics": {}}])
def test_descriptor_without_a_double_check_report_is_rejected(descriptor):
    with pytest.raises(ValueError, match="independent_semantics"):
        observe.observe(descriptor)


def test_inputs_are_deterministic_and_cover_both_flag_values():
    assert observe.inputs(16, 7) == observe.inputs(16, 7)
    for name in observe.FLAG_BITS:
        assert {flags[name] for _, flags in observe.inputs(16, 7)} == {False, True}
