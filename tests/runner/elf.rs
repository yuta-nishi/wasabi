extern crate alloc;

use wasabi::app::HELLO;
use wasabi::elf;

pub fn the_hello_is_an_executable_elf() {
    let header = elf::header(HELLO).expect("an ELF header");
    let segments = elf::segments(HELLO, header);
    let loads: alloc::vec::Vec<_> = segments
        .iter()
        .filter(|segment| segment.kind == elf::LOAD)
        .collect();
    // musl's static hello is four segments: headers/rodata, code, data and bss.
    assert_eq!(loads.len(), 4);

    // The entry point sits inside an executable segment.
    assert!(loads.iter().any(|segment| {
        segment.flags & elf::EXECUTE != 0
            && (segment.vaddr..segment.vaddr + segment.memory_size)
                .contains(&header.entry)
    }));

    // Every segment's bytes are in the file, and fit in the memory it asks for.
    for segment in &loads {
        assert!(segment.file_size <= segment.memory_size);
        assert!((segment.offset + segment.file_size) as usize <= HELLO.len());
    }

    // Thread-local storage starts from a template the file carries.
    assert!(segments.iter().any(|segment| segment.kind == elf::TLS));
}

pub fn something_that_is_not_an_elf_is_refused() {
    assert!(elf::header(b"\x7fEL").is_none());
    assert!(elf::header(&[0; 64]).is_none());
}
