use earendel_core::developer_contract::requests_project_archive;
use earendel_core::developer_intent::{project_archive_request, routed_contract, FOLLOW_LABEL_EN};
use serde_json::json;

#[test]
fn language_versions_do_not_change_the_delivery_format() {
    for language in ["Python", "Python3", "Python 3", "Python 3.12", "Rust 1.91", "Node.js 22"] {
        for ask in [
            format!("Preparami un programma {language} in uno ZIP scaricabile con un solo file sorgente."),
            format!("Write a script in {language} as a ZIP with its sources."),
        ] {
            assert!(project_archive_request(&ask), "{ask}");
        }
        for ask in [
            format!("Create a program in {language} that stores results in a ZIP."),
            format!("Crea un programma {language} che cerca in uno ZIP i file più recenti."),
        ] {
            assert!(!project_archive_request(&ask), "{ask}");
        }
    }
}

#[test]
fn a_named_container_is_not_one_of_its_own_members() {
    for request in [
        "Mi prepari uno ZIP scaricabile chiamato minuti.zip con il solo file minuti.py, in Python 3?",
        "Create a downloadable ZIP named `counts-v2.zip` containing just `sum.py`.",
        "Build a ZIP archive called tools.zip with Rust sources.",
        "Vorrei un archivio ZIP denominato orari.zip con un programma in Python.",
    ] {
        assert!(project_archive_request(request), "{request}");
        let wire = routed_contract(request, &json!({"runtime":"generic", "delivery":"auto"}));
        assert!(requests_project_archive(&wire), "{request}");
    }
    for request in [
        "Create a ZIP named results.zip containing data from my Python program.",
        "Leggi uno ZIP chiamato orari.zip con il file Python già presente.",
        "Please resend the existing ZIP called report.zip with the source files.",
        "Make a ZIP named copies.zip with another.zip and a Python script.",
        "Build a Python tool that opens a ZIP named data.zip with a script in it.",
    ] {
        assert!(!project_archive_request(request), "{request}");
    }
}

#[test]
fn packaging_is_independent_of_member_qualifiers_and_punctuation() {
    use earendel_core::developer_intent::{asks_for_data_file, source_project_request};
    for (container, member) in [
        (
            "Mi serve un archivio ZIP scaricabile",
            "un solo file sorgente Ruby 3.2 `tally.rb`",
        ),
        (
            "Preparami un file ZIP",
            "il piccolo modulo da terminale, `src/lib.rs`",
        ),
        ("Could you give me a ZIP file", "only `delta.mjs`"),
        ("A downloadable ZIP", "one executable .sh file"),
        ("Un file ZIP scaricabile", "il modulo `data.py`"),
        ("A ZIP", "only `report.js`"),
        (
            "Un archivio ZIP",
            "un programma che legge da stdin e stampa la media",
        ),
        (
            "Make a ZIP",
            "implement a command-line utility to count lines",
        ),
    ] {
        for join in [", ", ": ", ". ", " — ", "?\n", " "] {
            let request = format!("{container}{join}{member}.");
            assert!(project_archive_request(&request), "{request}");
            assert!(source_project_request(&request), "{request}");
            assert!(!asks_for_data_file(&request), "{request}");
        }
    }
    for request in [
        "Una consegna in ZIP, per favore. Scrivi in Python un programma che legga da terminale.",
        "Could you give me a zip with a single source file in JavaScript, called `odd.js`?",
        "Mi prepari uno ZIP con il solo file Ruby 3 `color.rb`? Mostra il colore scelto.",
        "Crea uno ZIP da scaricare. Dentro solo un file `.lua`.",
        "Build a terminal program in Python to pick a random card. Delivery format: ZIP.",
        "Scrivi uno script bash che stampi il numero dei file. Uno ZIP, grazie.",
        "Vorrei un solo file sorgente `beacon.py` in uno ZIP scaricabile. Legge un ID e stampa il nome.",
    ] {
        assert!(project_archive_request(request), "{request}");
    }
}

#[test]
fn software_mentioned_beside_an_archive_need_not_be_its_content() {
    for request in [
        "Please resend the downloadable ZIP containing the Python source `ready.py`.",
        "Dammi di nuovo lo ZIP col programma Ruby che mi hai già consegnato.",
        "Could you give me the ZIP with my existing Node script?",
        "Make a ZIP archive with the invoices exported by my Python script.",
        "Crea uno ZIP con i risultati dello script `task.py`.",
        "Generate a ZIP of the CSV files. Use a Python script to do it.",
        "Read backup.zip, then implement a simple Ruby tool.",
        "Dato uno ZIP, scrivi uno script Python per estrarre le immagini.",
        "Make a ZIP viewer in Rust. It should open `test.zip`.",
        "Create a ZIP file reader in Python.",
        "Crea un programma per comprimere file in uno ZIP scaricabile.",
        "Write a Python utility with ZIP support. Save results in a downloadable ZIP.",
        "Build a command-line utility. Its output format is ZIP.",
        "Scrivi uno script Python, senza allegare uno ZIP.",
        "Do not give me a ZIP. Write a standalone Python program.",
        "How do I build a ZIP with `simple.sh`?",
        "Send me the ZIP with `hello.py`.",
        "Mandami lo ZIP del programma Python.",
        "Make a ZIP containing only `source.csv`.",
        "Please inspect this ZIP containing a Python source file.",
        "Write a Python program that saves final.csv as ZIP.",
        "Build a script that stores each program in a ZIP file.",
        "Write a program. ZIP is its output format.",
    ] {
        assert!(!project_archive_request(request), "{request}");
    }
}

#[test]
fn a_zip_can_describe_its_program_by_filename_before_explaining_what_it_does() {
    use earendel_core::developer_intent::{asks_for_data_file, source_project_request};
    for request in [
        "Create a downloadable ZIP archive with only `roll.js`, a Node script that throws dice.",
        "Prepara uno ZIP scaricabile con il solo file \"area.rb\", uno script Ruby per calcolare superfici.",
        "Make a zip containing just a Python 3 program to show a countdown.",
        "Build a ZIP with src/main.rs and Cargo.toml for a Rust command-line application.",
        "Crea un archivio ZIP da scaricare contenente solo `clock.py` e `test_clock.py`. Usa Python.",
        "Write a Python program for checking a calendar. Deliver a ZIP with only `month.py`.",
    ] {
        assert!(source_project_request(request), "{request}");
        assert!(project_archive_request(request), "{request}");
        assert!(!asks_for_data_file(request), "{request}");
        let wire = routed_contract(request, &json!({"runtime":"generic", "delivery":"auto"}));
        assert!(requests_project_archive(&wire), "{wire}");
    }
    for request in [
        "Create a downloadable ZIP containing just `sales.csv`, produced by a Python program.",
        "Create a ZIP with the existing script `index.js` from my project.",
        "Prepara uno ZIP scaricabile con i dati prodotti da `calc.py`.",
        "Write a Python utility that creates a downloadable ZIP archive with just one file.",
        "Write a tool in Rust to read a folder and return a ZIP containing only `start.sh`.",
        "Make a Python tool that prints \"create a ZIP containing only tool.py\".",
        "Please send the existing `demo.zip` again.",
    ] {
        assert!(!project_archive_request(request), "{request}");
    }
}

#[test]
fn the_format_of_a_requested_source_download_survives_ordinary_phrasing() {
    for request in [
        "Mi fai uno script Python per contare i caratteri? Mandamelo in uno ZIP.",
        "Vorrei una piccola utility da terminale. Alla fine dammi un unico file zip con il codice.",
        "Scrivimi un programma in Python e metti tutto in un archivio ZIP scaricabile.",
        "Prepara uno script Python in un solo file. Me lo passi in formato zip?",
        "Crea un progetto Cargo con due moduli. Allegami lo zip dei sorgenti.",
        "Crea lo ZIP di uno script Python.",
        "Build a small Python CLI. Please send me a ZIP with the source code.",
        "Write a single Python script named echo.py and package it as a zip.",
        "Could you build a tiny offline app and give me the whole project as a downloadable ZIP file?",
        "Build a Rust program for reading zips. Zip up the sources.",
        "Write a Python utility. Put everything in one zip archive.",
        "Prepare a Node project. Attach the source ZIP.",
    ] {
        assert!(project_archive_request(request), "{request}");
    }
}

#[test]
fn archive_input_output_and_examples_are_not_source_delivery() {
    for request in [
        "Build a Python program that reads a ZIP archive and writes a CSV.",
        "Build a CLI in Rust to read a directory and return a zip.",
        "Create a Python program. Save the selected photos in one ZIP archive.",
        "Write a Python script that sends a ZIP file to each subscriber.",
        "Build a Python tool to read invoice files and send a ZIP.",
        "Create a Python program saving in ZIP format.",
        "Crea un programma Python che metta tutto in uno ZIP quando lo eseguo.",
        "Scrivi uno script Python che crei file zip e li invii al server.",
        "Prepara un progetto Python. Non consegnarmi il progetto in formato ZIP.",
        "Make a Python project. Do not send me a zip with the sources.",
        "Build a Python project. Deliver the project ZIP reader.",
        "Build a Python program. Attach a zip with sample images.",
        "Create a Python app. Print “Deliver a ZIP” in the help message.",
        "Give me the existing project ZIP.",
        "Make a ZIP file of three poems.",
    ] {
        assert!(!project_archive_request(request), "{request}");
    }
    let earlier = format!(
        "Write a Python program. Deliver the project ZIP.{FOLLOW_LABEL_EN}Now just fix the title."
    );
    assert!(!project_archive_request(&earlier));
}

#[test]
fn automatic_delivery_still_respects_an_explicit_source_archive() {
    let request = "Write a single Python script named echo.py. Put it in a ZIP.";
    for route in [
        json!({"runtime":"python"}),
        json!({"runtime":"python","delivery":"auto"}),
    ] {
        let wire = routed_contract(request, &route);
        assert!(requests_project_archive(&wire), "{wire}");
    }
}

#[test]
fn the_archive_itself_can_be_the_requested_container_for_a_new_program() {
    use earendel_core::developer_intent::source_project_request;
    for request in [
        "Mi prepari uno ZIP con un piccolo programma Python che giochi a dadi?",
        "Puoi creare uno zip contenente uno script in Python e un README?",
        "Can you make me a ZIP with a small Rust CLI that prints a calendar?",
        "Crea un progetto Python in formato ZIP.",
        "Puoi preparare un archivio ZIP con uno script Python per contare le vocali?",
        "Fammi uno ZIP con dentro uno strumento da riga di comando in Python.",
        "Mi serve uno zip con un programma Python per fare conversioni.",
        "I need a zip containing a small Node script to draw a map.",
        "Give me a ZIP with a Python script that rolls a die.",
    ] {
        assert!(source_project_request(request), "{request}");
        assert!(project_archive_request(request), "{request}");
    }
    for request in [
        "Mi prepari uno ZIP con un preventivo e due fatture?",
        "Ricompattami i documenti in un nuovo ZIP.",
        "Zip everything in the attached folder.",
        "Mandami di nuovo lo ZIP del progetto che mi hai già dato.",
        "Send me another copy of the project ZIP.",
        "Give me the project ZIP.",
        "I need a ZIP with the existing Python project.",
        "Mi serve lo ZIP del progetto Python esistente.",
        "Fammi uno ZIP con dentro i documenti del progetto Python.",
        "Write a tool that should read images and put everything in a zip.",
    ] {
        assert!(!source_project_request(request), "{request}");
        assert!(!project_archive_request(request), "{request}");
    }
}
