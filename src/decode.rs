use iced_x86::{
    Decoder, DecoderOptions, Formatter, Instruction, IntelFormatter, Mnemonic, OpKind, Register,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Data,
    Control,
    Stack,
    Simd,
    System,
    Other,
}

#[derive(Clone, Debug)]
pub struct Decoded {
    pub assembly: String,
    pub explanation: String,
    pub category: Category,
    pub explanation_covered: bool,
    pub bytes: Vec<u8>,
}

pub fn decode(ip: u64, bytes: &[u8]) -> Option<Decoded> {
    decode_bitness(64, ip, bytes)
}

pub fn decode_bitness(bitness: u32, ip: u64, bytes: &[u8]) -> Option<Decoded> {
    if bytes.is_empty() {
        return None;
    }
    let mut decoder = Decoder::with_ip(bitness, bytes, ip, DecoderOptions::NONE);
    let instruction = decoder.decode();
    if instruction.is_invalid() {
        return None;
    }
    let mut formatter = IntelFormatter::new();
    formatter.options_mut().set_rip_relative_addresses(true);
    let mut assembly = String::new();
    formatter.format(&instruction, &mut assembly);
    let explanation = explain(&instruction);
    let category = category(&instruction);
    let explanation_covered = explanation_covered(&instruction);
    let count = instruction.len().min(bytes.len());
    Some(Decoded {
        assembly,
        explanation,
        category,
        explanation_covered,
        bytes: bytes[..count].to_vec(),
    })
}

fn explanation_covered(instruction: &Instruction) -> bool {
    let name = format!("{:?}", instruction.mnemonic());
    if vector_explanation(instruction).is_some() {
        return true;
    }
    if matches!(name.as_str(), "Movsd" | "Cmpsd") && !has_implicit_string_memory(instruction) {
        return false;
    }
    condition_phrase(&name).is_some()
        || matches!(
            name.as_str(),
            "Mov"
                | "Movzx"
                | "Movsx"
                | "Movsxd"
                | "Lea"
                | "Xchg"
                | "Add"
                | "Adc"
                | "Sub"
                | "Sbb"
                | "Mul"
                | "Imul"
                | "Div"
                | "Idiv"
                | "Inc"
                | "Dec"
                | "Neg"
                | "And"
                | "Or"
                | "Xor"
                | "Not"
                | "Test"
                | "Cmp"
                | "Shl"
                | "Shr"
                | "Sar"
                | "Sal"
                | "Rol"
                | "Ror"
                | "Rcl"
                | "Rcr"
                | "Bt"
                | "Bts"
                | "Btr"
                | "Btc"
                | "Xadd"
                | "Cmpxchg"
                | "Jmp"
                | "Jcxz"
                | "Jecxz"
                | "Jrcxz"
                | "Loop"
                | "Loope"
                | "Loopne"
                | "Call"
                | "Ret"
                | "Retf"
                | "Push"
                | "Pop"
                | "Enter"
                | "Leave"
                | "Nop"
                | "Pause"
                | "Syscall"
                | "Sysret"
                | "Cpuid"
                | "Hlt"
                | "Cli"
                | "Sti"
                | "Rdtsc"
                | "Rdtscp"
                | "Swapgs"
                | "Int"
                | "Int3"
                | "Lfence"
                | "Mfence"
                | "Sfence"
                | "Ucomiss"
                | "Ucomisd"
                | "Addps"
                | "Vaddps"
                | "Addpd"
                | "Vaddpd"
                | "Addss"
                | "Vaddss"
                | "Addsd"
                | "Vaddsd"
                | "Movaps"
                | "Vmovaps"
                | "Movups"
                | "Vmovups"
                | "Movsb"
                | "Movsw"
                | "Movsd"
                | "Movsq"
                | "Stosb"
                | "Stosw"
                | "Stosd"
                | "Stosq"
                | "Lodsb"
                | "Lodsw"
                | "Lodsd"
                | "Lodsq"
                | "Scasb"
                | "Scasw"
                | "Scasd"
                | "Scasq"
                | "Cmpsb"
                | "Cmpsw"
                | "Cmpsd"
                | "Cmpsq"
        )
}

fn vector_explanation(instruction: &Instruction) -> Option<String> {
    let name = format!("{:?}", instruction.mnemonic());
    if matches!(name.as_str(), "Movsd" | "Cmpsd") && has_implicit_string_memory(instruction) {
        return None;
    }
    let base = name.strip_prefix('V').unwrap_or(&name).to_ascii_lowercase();
    let (operation, kind) = ["ps", "pd", "ss", "sd"].into_iter().find_map(|suffix| {
        base.strip_suffix(suffix)
            .map(|operation| (operation, suffix))
    })?;
    let value_kind = match kind {
        "ps" => "packed single-precision floating-point values",
        "pd" => "packed double-precision floating-point values",
        "ss" => "scalar single-precision floating-point values",
        "sd" => "scalar double-precision floating-point values",
        _ => return None,
    };
    let dst = operand(instruction, 0);
    let src = operand(instruction, 1);
    let third = operand(instruction, 2);
    let vector_sources = if instruction.op_count() > 2 {
        format!("{src} and {third}")
    } else {
        src.clone()
    };
    let upper_lane_note =
        if name.starts_with('V') && instruction.op_count() > 2 && matches!(kind, "ss" | "sd") {
            format!("; copy upper elements from {src}")
        } else {
            String::new()
        };
    let explanation = match operation {
        "add" => format!("Add {value_kind} from {vector_sources} into {dst}{upper_lane_note}"),
        "sub" if instruction.op_count() > 2 => format!(
            "Subtract {third} from {src} and place the {value_kind} result in {dst}{upper_lane_note}"
        ),
        "sub" => format!("Subtract {value_kind} in {src} from {dst}"),
        "mul" if instruction.op_count() > 2 => format!(
            "Multiply {value_kind} in {src} by {third} and place the result in {dst}{upper_lane_note}"
        ),
        "mul" => format!("Multiply {value_kind} in {dst} by {src}"),
        "div" if instruction.op_count() > 2 => format!(
            "Divide {value_kind} in {src} by {third} and place the result in {dst}{upper_lane_note}"
        ),
        "div" => format!("Divide {value_kind} in {dst} by {src}"),
        "sqrt" => {
            format!("Calculate the square root of {value_kind} in {src} and place it in {dst}")
        }
        "min" => format!("Select the minimum {value_kind} from {dst} and {src}"),
        "max" => format!("Select the maximum {value_kind} from {dst} and {src}"),
        "and" => format!("Combine {value_kind} in {dst} and {src} with bitwise AND"),
        "or" => format!("Combine {value_kind} in {dst} and {src} with bitwise OR"),
        "xor" => format!("Combine {value_kind} in {dst} and {src} with bitwise exclusive OR"),
        "movap" => format!("Move aligned {value_kind} from {src} into {dst}"),
        "movup" => format!("Move unaligned {value_kind} from {src} into {dst}"),
        "mov" if instruction.op_count() > 2 && kind == "ss" => format!(
            "Move the scalar single-precision value from {third} into {dst}; copy upper elements from {src}"
        ),
        "mov" if instruction.op_count() > 2 && kind == "sd" => format!(
            "Move the scalar double-precision value from {third} into {dst}; copy upper elements from {src}"
        ),
        "mov" => format!("Move {value_kind} from {src} into {dst}"),
        _ => return None,
    };
    Some(explanation)
}

fn condition_phrase(name: &str) -> Option<&'static str> {
    let suffix = name
        .strip_prefix("Cmov")
        .or_else(|| name.strip_prefix("Set"))
        .or_else(|| name.strip_prefix('J'))?;
    Some(match suffix {
        "o" => "the overflow flag is set",
        "no" => "the overflow flag is clear",
        "b" | "c" | "nae" => "the carry flag is set (unsigned below)",
        "ae" | "nb" | "nc" => "the carry flag is clear (unsigned above or equal)",
        "e" | "z" => "the zero flag is set",
        "ne" | "nz" => "the zero flag is clear",
        "be" | "na" => "the carry or zero flag is set (unsigned below or equal)",
        "a" | "nbe" => "the carry and zero flags are clear (unsigned above)",
        "s" => "the sign flag is set",
        "ns" => "the sign flag is clear",
        "p" | "pe" => "the parity flag is set",
        "np" | "po" => "the parity flag is clear",
        "l" | "nge" => "the sign and overflow flags differ (signed less)",
        "ge" | "nl" => "the sign and overflow flags match (signed greater or equal)",
        "le" | "ng" => {
            "the zero flag is set or the sign and overflow flags differ (signed less or equal)"
        }
        "g" | "nle" => {
            "the zero flag is clear and the sign and overflow flags match (signed greater)"
        }
        "cxz" => "CX is zero",
        "ecxz" => "ECX is zero",
        "rcxz" => "RCX is zero",
        _ => return None,
    })
}

fn has_implicit_string_memory(instruction: &Instruction) -> bool {
    is_memory_operand(instruction.op0_kind()) && is_memory_operand(instruction.op1_kind())
}

fn string_repeat_suffix(instruction: &Instruction, compare_flags: bool) -> String {
    if compare_flags && instruction.has_repne_prefix() {
        " repeatedly while the count register is nonzero and the zero flag is clear".into()
    } else if compare_flags && instruction.has_rep_prefix() {
        " repeatedly while the count register is nonzero and the zero flag is set".into()
    } else if instruction.has_rep_prefix() || instruction.has_repne_prefix() {
        " repeatedly while the count register is nonzero".into()
    } else {
        String::new()
    }
}

fn is_memory_operand(kind: OpKind) -> bool {
    matches!(
        kind,
        OpKind::Memory
            | OpKind::MemorySegSI
            | OpKind::MemorySegESI
            | OpKind::MemorySegRSI
            | OpKind::MemorySegDI
            | OpKind::MemorySegEDI
            | OpKind::MemorySegRDI
            | OpKind::MemoryESDI
            | OpKind::MemoryESEDI
            | OpKind::MemoryESRDI
    )
}

fn category(instruction: &Instruction) -> Category {
    let name = format!("{:?}", instruction.mnemonic());
    let lower = name.to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "Movsb"
            | "Movsw"
            | "Movsq"
            | "Stosb"
            | "Stosw"
            | "Stosd"
            | "Stosq"
            | "Lodsb"
            | "Lodsw"
            | "Lodsd"
            | "Lodsq"
            | "Scasb"
            | "Scasw"
            | "Scasd"
            | "Scasq"
            | "Cmpsb"
            | "Cmpsw"
            | "Cmpsq"
    ) || (matches!(name.as_str(), "Movsd" | "Cmpsd") && has_implicit_string_memory(instruction))
    {
        return Category::Data;
    }
    if matches!(
        name.as_str(),
        "Jmp" | "Call" | "Ret" | "Retf" | "Iret" | "Iretd" | "Iretq" | "Loop" | "Loope" | "Loopne"
    ) || name.starts_with('J')
    {
        Category::Control
    } else if matches!(
        name.as_str(),
        "Push"
            | "Pop"
            | "Pusha"
            | "Popa"
            | "Pushad"
            | "Popad"
            | "Pushfd"
            | "Popfd"
            | "Pushfq"
            | "Popfq"
            | "Enter"
            | "Leave"
    ) {
        Category::Stack
    } else if lower.starts_with('v')
        || lower.ends_with("ps")
        || lower.ends_with("pd")
        || lower.ends_with("ss")
        || lower.ends_with("sd")
    {
        Category::Simd
    } else if matches!(
        name.as_str(),
        "Syscall"
            | "Sysret"
            | "Cpuid"
            | "Cli"
            | "Sti"
            | "Hlt"
            | "Rdtsc"
            | "Rdtscp"
            | "Swapgs"
            | "Wbinvd"
            | "Invd"
            | "Int"
            | "Int3"
    ) {
        Category::System
    } else if matches!(
        name.as_str(),
        "Mov"
            | "Movzx"
            | "Movsx"
            | "Movsxd"
            | "Lea"
            | "Xchg"
            | "Add"
            | "Adc"
            | "Sub"
            | "Sbb"
            | "Mul"
            | "Imul"
            | "Div"
            | "Idiv"
            | "Inc"
            | "Dec"
            | "Neg"
            | "And"
            | "Or"
            | "Xor"
            | "Not"
            | "Test"
            | "Cmp"
            | "Shl"
            | "Shr"
            | "Sar"
            | "Rol"
            | "Ror"
            | "Bt"
            | "Bts"
            | "Btr"
            | "Btc"
            | "Nop"
            | "Pause"
            | "Xadd"
            | "Cmpxchg"
    ) || name.starts_with("Cmov")
        || name.starts_with("Set")
    {
        Category::Data
    } else {
        Category::Other
    }
}

fn explain(i: &Instruction) -> String {
    use Mnemonic::*;
    let m = i.mnemonic();
    let dst = operand(i, 0);
    let src = operand(i, 1);
    let name = format!("{m:?}");
    if let Some(condition) = condition_phrase(&name) {
        if name.starts_with('J') {
            return format!("Jump if {condition}");
        }
        if name.starts_with("Cmov") {
            return format!("Copy {} into {} if {condition}", src, dst);
        }
        if name.starts_with("Set") {
            return format!("Set {} to 1 if {condition}, otherwise set it to 0", dst);
        }
    }
    if let Some(explanation) = vector_explanation(i) {
        return explanation;
    }
    match m {
        Mov if i.op0_kind() == OpKind::Memory => format!("Write {} to memory at {}", src, dst),
        Mov if i.op1_kind() == OpKind::Memory => format!("Read memory at {} into {}", src, dst),
        Mov => format!("Copy {} into {}", src, dst),
        Movzx => format!("Copy {} into {}, filling upper bits with zero", src, dst),
        Movsx | Movsxd => format!("Copy {} into {}, extending its sign", src, dst),
        Lea => format!("Calculate the address expression {} into {}", src, dst),
        Xor if i.op0_kind() == OpKind::Register
            && i.op1_kind() == OpKind::Register
            && i.op0_register() == i.op1_register() =>
        {
            format!("Set {} to zero", dst)
        }
        Xor => format!("Combine {} and {} with bitwise exclusive OR", dst, src),
        Add => format!("Add {} to {}", src, dst),
        Adc => format!("Add {} and the carry flag to {}", src, dst),
        Sub => format!("Subtract {} from {}", src, dst),
        Sbb => format!("Subtract {} and the carry flag from {}", src, dst),
        Cmp => format!(
            "Compare {} with {} by subtraction and update flags",
            dst, src
        ),
        Test => format!("Test the bits in {} against {} and update flags", dst, src),
        And => format!("Combine {} and {} with bitwise AND", dst, src),
        Or => format!("Combine {} and {} with bitwise OR", dst, src),
        Inc => format!("Increase {} by one", dst),
        Dec => format!("Decrease {} by one", dst),
        Neg => format!("Negate {}", dst),
        Not => format!("Invert every bit in {}", dst),
        Imul if i.op_count() == 1 => format!("Multiply the signed implicit accumulator by {}", dst),
        Imul if i.op_count() == 3 => format!("Multiply {} by {} using signed arithmetic and place the result in {}", operand(i, 1), operand(i, 2), dst),
        Imul => format!("Multiply {} by {} using signed arithmetic", dst, src),
        Mul => format!("Multiply the unsigned implicit accumulator by {}", dst),
        Idiv => format!("Divide the signed implicit dividend by {}", dst),
        Div => format!("Divide the unsigned implicit dividend by {}", dst),
        Jmp => format!("Jump to {}", dst),
        Call => format!("Call the target at {}", dst),
        Ret => "Return to the caller".into(),
        Push => format!("Push {} onto the stack", dst),
        Pop => format!("Pop the top stack value into {}", dst),
        Nop => "Perform no operation".into(),
        Pause => "Wait briefly in a spin loop".into(),
        Syscall => "Enter the operating system syscall handler".into(),
        Sysret => "Return from the syscall handler".into(),
        Cpuid => "Read processor identification and feature information".into(),
        Hlt => "Halt processor execution until an interrupt".into(),
        Addps | Vaddps => "Add packed single-precision floating-point values".into(),
        Addpd | Vaddpd => "Add packed double-precision floating-point values".into(),
        Addss | Vaddss => "Add scalar single-precision floating-point values".into(),
        Addsd | Vaddsd => "Add scalar double-precision floating-point values".into(),
        Movaps | Vmovaps => "Move aligned packed floating-point values".into(),
        Movups | Vmovups => "Move unaligned packed floating-point values".into(),
        Shl | Sal => format!("Shift the bits in {} left by {}", dst, src),
        Shr => format!("Shift the bits in {} right with zero fill by {}", dst, src),
        Sar => format!("Shift the bits in {} right while preserving the sign bit by {}", dst, src),
        Rol => format!("Rotate the bits in {} left by {}", dst, src),
        Ror => format!("Rotate the bits in {} right by {}", dst, src),
        Rcl => format!("Rotate the bits in {} left through the carry flag by {}", dst, src),
        Rcr => format!("Rotate the bits in {} right through the carry flag by {}", dst, src),
        Bt => format!("Test bit {} in {} and copy it to the carry flag", src, dst),
        Bts => format!("Set bit {} in {} and copy its previous value to the carry flag", src, dst),
        Btr => format!("Clear bit {} in {} and copy its previous value to the carry flag", src, dst),
        Btc => format!("Complement bit {} in {} and copy its previous value to the carry flag", src, dst),
        Xadd => format!("Add {} to {}; place the old {} value in {}", src, dst, dst, src),
        Cmpxchg => format!("Compare the accumulator with {}; if equal, store {}, otherwise load {} into the accumulator", dst, src, dst),
        Enter => "Create a stack frame and allocate local storage".into(),
        Leave => "Restore the previous stack frame".into(),
        Loop => "Decrement the count register and jump if it is not zero".into(),
        Loope => "Decrement the count register and jump if it is not zero and the zero flag is set".into(),
        Loopne => "Decrement the count register and jump if it is not zero and the zero flag is clear".into(),
        Ucomiss => "Compare scalar single-precision values and update flags without signaling for quiet NaNs".into(),
        Ucomisd => "Compare scalar double-precision values and update flags without signaling for quiet NaNs".into(),
        Rdtsc => "Read the processor time-stamp counter".into(),
        Rdtscp => "Read the processor time-stamp counter and auxiliary processor identifier".into(),
        Swapgs => "Exchange the GS base with the kernel GS base".into(),
        Cli => "Clear the interrupt-enable flag".into(),
        Sti => "Set the interrupt-enable flag".into(),
        Int => format!("Invoke software interrupt {}", dst),
        Int3 => "Invoke the breakpoint interrupt".into(),
        Lfence => "Wait for prior loads to become globally visible before later loads".into(),
        Sfence => "Wait for prior stores to become globally visible before later stores".into(),
        Mfence => "Wait for prior loads and stores to become globally visible".into(),
        Movsb | Movsw | Movsd | Movsq if has_implicit_string_memory(i) => format!("Copy one string element from the source address to the destination address{}", string_repeat_suffix(i, false)),
        Stosb | Stosw | Stosd | Stosq => format!("Store the accumulator value to the destination string element{}", string_repeat_suffix(i, false)),
        Lodsb | Lodsw | Lodsd | Lodsq => format!("Load a source string element into the accumulator{}", string_repeat_suffix(i, false)),
        Scasb | Scasw | Scasd | Scasq => format!("Compare the accumulator value with the destination string element{}", string_repeat_suffix(i, true)),
        Cmpsb | Cmpsw | Cmpsq => format!("Compare source and destination string elements{}", string_repeat_suffix(i, true)),
        Cmpsd if has_implicit_string_memory(i) => format!("Compare source and destination string elements{}", string_repeat_suffix(i, true)),
        _ => format!("Execute the decoded {} instruction", format_mnemonic(m)),
    }
}

fn format_mnemonic(m: Mnemonic) -> String {
    format!("{m:?}").to_ascii_lowercase()
}

fn operand(i: &Instruction, index: u32) -> String {
    match i.op_kind(index) {
        OpKind::Register => format!("{:?}", i.op_register(index)).to_ascii_uppercase(),
        OpKind::Immediate8 | OpKind::Immediate8_2nd => format!("0x{:X}", i.immediate8()),
        OpKind::Immediate16 => format!("0x{:X}", i.immediate16()),
        OpKind::Immediate32 => format!("0x{:X}", i.immediate32()),
        OpKind::Immediate64 => format!("0x{:X}", i.immediate64()),
        OpKind::Immediate8to16 => format!("{}", i.immediate8to16()),
        OpKind::Immediate8to32 => format!("{}", i.immediate8to32()),
        OpKind::Immediate8to64 => format!("{}", i.immediate8to64()),
        OpKind::Immediate32to64 => format!("{}", i.immediate32to64()),
        OpKind::NearBranch16 => format!("0x{:X}", i.near_branch16()),
        OpKind::NearBranch32 => format!("0x{:X}", i.near_branch32()),
        OpKind::NearBranch64 => format!("0x{:X}", i.near_branch64()),
        OpKind::Memory => memory_operand(i),
        _ => "operand".to_string(),
    }
}

fn memory_operand(i: &Instruction) -> String {
    let base = i.memory_base();
    let index = i.memory_index();
    let mut expression = String::new();
    if base != Register::None {
        expression.push_str(&format!("{:?}", base).to_ascii_uppercase());
    }
    if index != Register::None {
        if !expression.is_empty() {
            expression.push('+');
        }
        expression
            .push_str(&format!("{:?}*{}", index, i.memory_index_scale()).to_ascii_uppercase());
    }
    let displacement = if i.is_ip_rel_memory_operand() {
        i.ip_rel_memory_address()
            .wrapping_sub(i.ip().wrapping_add(i.len() as u64)) as i64
    } else {
        i.memory_displacement64() as i64
    };
    if displacement != 0 {
        if expression.is_empty() {
            expression.push_str(&format!("{displacement:#x}"));
        } else if displacement > 0 {
            expression.push_str(&format!("+{displacement:#x}"));
        } else {
            expression.push_str(&format!("-{:#x}", displacement.unsigned_abs()));
        }
    }
    if expression.is_empty() {
        "memory".into()
    } else {
        format!("[{expression}]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_known_x64_instruction_and_preserves_provenance_bytes() {
        let decoded = decode(0x1000, &[0x48, 0x31, 0xC0]).unwrap();
        assert_eq!(decoded.assembly, "xor rax,rax");
        assert!(decoded.explanation.contains("Set RAX to zero"));
        assert_eq!(decoded.bytes, [0x48, 0x31, 0xC0]);
    }
    #[test]
    fn invalid_or_empty_bytes_are_never_fabricated() {
        assert!(decode(0, &[]).is_none());
        assert!(decode(0, &[0x0F]).is_none());
    }

    #[test]
    fn memory_load_store_and_address_calculation_have_distinct_meanings() {
        let load = decode(0x1000, &[0x48, 0x8B, 0x03]).unwrap();
        let store = decode(0x1000, &[0x48, 0x89, 0x03]).unwrap();
        let lea = decode(0x1000, &[0x48, 0x8D, 0x43, 0x08]).unwrap();
        assert!(load.explanation.starts_with("Read memory"));
        assert!(store.explanation.starts_with("Write"));
        assert!(lea.explanation.starts_with("Calculate the address"));
    }

    #[test]
    fn conditional_branch_and_simd_semantics_are_explained() {
        let branch = decode(0x1000, &[0x75, 0x01]).unwrap();
        let simd = decode(0x1000, &[0x0F, 0x58, 0xC1]).unwrap();
        assert_eq!(branch.explanation, "Jump if the zero flag is clear");
        assert_eq!(simd.category, Category::Simd);
        assert!(simd.explanation.contains("single-precision"));
    }

    #[test]
    fn register_form_instruction_matrix_covers_more_than_200_distinct_encodings() {
        let mut cases = std::collections::HashSet::new();
        for opcode in [0x89u8, 0x01, 0x29, 0x21, 0x09, 0x31, 0x39, 0x85, 0x87] {
            for destination in 0u8..16 {
                for source in 0u8..16 {
                    let rex = 0x48 | ((source >> 3) << 2) | (destination >> 3);
                    let modrm = 0xC0 | ((source & 7) << 3) | (destination & 7);
                    let decoded = decode(0x1400_0000, &[rex, opcode, modrm]).unwrap();
                    assert!(decoded.explanation_covered, "{}", decoded.assembly);
                    assert_ne!(decoded.category, Category::Other, "{}", decoded.assembly);
                    cases.insert((opcode, decoded.assembly));
                }
            }
        }
        assert!(cases.len() >= 200);
    }

    #[test]
    fn x86_mode_rip_relative_and_signedness_are_preserved() {
        let x86 = decode_bitness(32, 0x401000, &[0x89, 0xD8]).unwrap();
        let rip_relative =
            decode(0x1400_1000, &[0x48, 0x8D, 0x05, 0x78, 0x56, 0x34, 0x12]).unwrap();
        let signed_divide = decode(0x1400_1000, &[0xF7, 0xF9]).unwrap();
        let unsigned_divide = decode(0x1400_1000, &[0xF7, 0xF1]).unwrap();
        assert!(x86.assembly.starts_with("mov eax,ebx"));
        assert!(
            rip_relative.assembly.contains("rip"),
            "{} / {}",
            rip_relative.assembly,
            rip_relative.explanation
        );
        assert!(signed_divide.explanation.contains("signed"));
        assert!(unsigned_divide.explanation.contains("unsigned"));
    }

    #[test]
    fn conditional_data_operations_and_bit_manipulation_are_explained() {
        let cmovne = decode(0x1000, &[0x48, 0x0F, 0x45, 0xC3]).unwrap();
        let setne = decode(0x1000, &[0x0F, 0x95, 0xC0]).unwrap();
        let shift = decode(0x1000, &[0xD1, 0xE0]).unwrap();
        let bit_test = decode(0x1000, &[0x0F, 0xA3, 0xD8]).unwrap();
        let exchange_add = decode(0x1000, &[0x0F, 0xC1, 0x01]).unwrap();
        assert!(cmovne.explanation.contains("if the zero flag is clear"));
        assert!(setne.explanation.contains("otherwise set it to 0"));
        assert!(shift.explanation.contains("Shift the bits"));
        assert!(bit_test.explanation.contains("carry flag"));
        assert!(exchange_add.explanation.contains("old"));
        assert!(
            [cmovne, setne, shift, bit_test, exchange_add]
                .iter()
                .all(|decoded| decoded.explanation_covered)
        );
    }

    #[test]
    fn implicit_and_three_operand_multiply_explanations_use_real_operands() {
        let implicit_unsigned = decode(0x1000, &[0xF7, 0xE3]).unwrap();
        let two_operand_signed = decode(0x1000, &[0x0F, 0xAF, 0xC3]).unwrap();
        let three_operand_signed = decode(0x1000, &[0x6B, 0xC3, 0x04]).unwrap();
        let immediate_move = decode(0x1000, &[0xB8, 0x0A, 0, 0, 0]).unwrap();
        assert!(
            implicit_unsigned
                .explanation
                .contains("unsigned implicit accumulator")
        );
        assert!(two_operand_signed.explanation.contains("signed arithmetic"));
        assert!(
            three_operand_signed
                .explanation
                .contains("using signed arithmetic")
        );
        assert!(three_operand_signed.explanation.contains("by 4"));
        assert!(immediate_move.explanation.contains("0xA"));
    }

    #[test]
    fn string_movsd_and_scalar_movsd_do_not_share_misleading_coverage() {
        let string_copy = decode(0x1000, &[0xA5]).unwrap();
        let scalar_copy = decode(0x1000, &[0xF2, 0x0F, 0x10, 0xC1]).unwrap();
        let repeated_copy = decode(0x1000, &[0xF3, 0xA4]).unwrap();
        assert!(
            string_copy.explanation.contains("string element"),
            "{} / {} / {}",
            string_copy.assembly,
            string_copy.explanation,
            string_copy.explanation_covered
        );
        assert!(string_copy.explanation_covered);
        assert!(
            repeated_copy
                .explanation
                .contains("repeatedly while the count")
        );
        assert!(scalar_copy.assembly.starts_with("movsd"));
        assert!(
            scalar_copy
                .explanation
                .contains("Move scalar double-precision"),
            "{} / {} / {}",
            scalar_copy.assembly,
            scalar_copy.explanation,
            scalar_copy.explanation_covered
        );
        assert!(scalar_copy.explanation_covered);
    }

    #[test]
    fn vector_explanations_use_all_operands_and_upper_lane_semantics() {
        let vector_add = decode(0x1000, &[0xC5, 0xF0, 0x58, 0xC2]).unwrap();
        let scalar_add = decode(0x1000, &[0xC5, 0xF2, 0x58, 0xC2]).unwrap();
        let packed_subtract = decode(0x1000, &[0x66, 0x0F, 0x5C, 0xC1]).unwrap();
        assert!(vector_add.explanation.contains("XMM1 and XMM2"));
        assert!(
            scalar_add
                .explanation
                .contains("copy upper elements from XMM1")
        );
        assert!(
            packed_subtract
                .explanation
                .contains("Subtract packed double"),
            "{} / {}",
            packed_subtract.assembly,
            packed_subtract.explanation
        );
        assert!(
            [vector_add, scalar_add, packed_subtract]
                .iter()
                .all(|decoded| decoded.explanation_covered)
        );
    }
}
