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
        ".incbin \"/etc/passwd\"",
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


def test_inputs_are_deterministic_and_cover_both_flag_values():
    assert observe.inputs(16, 7) == observe.inputs(16, 7)
    for name in observe.FLAG_BITS:
        assert {flags[name] for _, flags in observe.inputs(16, 7)} == {False, True}
