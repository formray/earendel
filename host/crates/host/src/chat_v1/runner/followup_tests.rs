use super::followup::{intent, Focus};

#[test]
fn problems_and_direct_corrections_do_not_need_a_copied_filename() {
    for request in [
        "Non funziona ancora.",
        "L'app non si apre più. Puoi risolvere?",
        "La schermata resta vuota dopo il login. Sistema il problema.",
        "Mancano i controlli che ti avevo chiesto.",
        "Puoi completarlo?",
        "Puoi sistemarla perché continua a bloccarsi?",
        "It won't launch on this machine.",
        "The keyboard shortcuts are still missing.",
        "The shortcuts don't work. Fix them without adding dependencies.",
        "Please fix the save button.",
        "No arranca y falta la vista semanal.",
        "L’application ne fonctionne pas.",
        "Die App stürzt ab.",
    ] {
        assert_eq!(intent(request), Some(Focus::Feedback), "{request}");
    }
}

#[test]
fn no_changes_from_explanations_or_withheld_permission() {
    for request in [
        "Non parte. Non cambiare niente.",
        "Perché non funziona?",
        "Manca la ricerca. Spiegami solo come aggiungerla.",
        "It crashes. Don't make any edits.",
        "The app is broken. Fix it only if I confirm.",
        "How do I fix it?",
        "It is incomplete. Reply in chat only.",
        "Non funziona, correggilo solo dopo il mio via.",
        "L'app non funziona, non intervenire per ora.",
        "Fix it after my go-ahead.",
        "Non funziona. Non voglio modifiche per ora.",
        "No arranca. No cambies nada.",
        "L’application ne fonctionne pas, ne modifie rien.",
        "Die App stürzt ab, bitte nichts ändern.",
    ] {
        assert_eq!(intent(request), Some(Focus::Discuss), "{request}");
    }
}

#[test]
fn retain_normal_routing_on_topic_changes_and_data() {
    for request in [
        "Riassumi il documento allegato, mancano alcune date?",
        "Which rows are missing the address?",
        "Is the PDF incomplete?",
        "Il foglio non si apre: cosa contiene?",
        "Find the missing values in the spreadsheet.",
        "Which values are missing from the report?",
        "Il documento non funziona. Apri il PDF.",
        "Search the web for fixes when an app crashes.",
        "Translate «Non parte, sistemalo».",
        "Tell me about this line:\n> It crashes immediately.",
        "Run the command `printf 'broken'`.",
        "What is a missing link?",
        "Thanks!",
        "Crea una nuova app per segnalare guasti.",
    ] {
        assert_eq!(intent(request), None, "{request}");
    }
}
