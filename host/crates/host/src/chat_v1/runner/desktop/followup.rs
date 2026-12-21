//! Only the person's recent instructions on this branch can select a target.
//! An assistant reply, tool result, attachment or webpage cannot authorize it.
use super::*;

pub(super) struct Plan {
    pub(super) url: Url,
    pub(super) goal: String,
    pub(super) manual: bool,
    pub(super) actions: bool,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Intent {
    Open,
    Control,
    Retry,
}

// Strip only standalone transitions at the beginning. Negations, destinations
// and the rest of the sentence still have to pass the normal intent checks.
pub(super) fn without_lead_in(text: &str) -> &str {
    let prefix = pycompat::pyre!(
        r"^(?:(?:ok|arc|allora|dai|ora|adesso|poi|quindi|now|then|please|per favore|puoi|potresti|could you|can you|would you|vorrei che|ti chiedo di)[, ]+)+"
    );
    prefix
        .finditer(text)
        .first()
        .map_or(text, |m| &text[m.end()..])
}

// Recognize the instruction, not a quoted phrase or a general question about ability.
fn intent(text: &str) -> Option<Intent> {
    let t = text.trim().to_lowercase();
    if t.len() > 480 || t.contains(['\n','\r','"','«','`',':','/','@']) ||
        pycompat::pyre!(r"\b(?:non|senza|without|don.t|not|never|simula|simulate|pretend|finta|invece|instead|altro|altra|divers[oa]|another|different|file|documento|document|terminale|terminal|app|progetto|project|mail|email|codice|script|example|esempio|www)\b|\w\.\w").is_search(&t) {
        return None;
    }
    let t = without_lead_in(&t);
    if pycompat::pyre!(r"^(?:(?:prendi|prendere|prendessi|assumi|assumere) (?:tu )?il controllo(?: (?:del|sul) (?:mio )?(?:mac|computer|pc|browser))?|(?:usa|controlla|utilizza) (?:tu )?il (?:mio )?(?:mac|computer|browser)|take (?:over|control)(?: of (?:my |the )?(?:mac|computer|browser))?|use (?:my |the |your )?(?:browser|mac|computer))(?:[ ,]+(?:tu|ora|adesso|allora|dai|please|now|per favore|per (?:farlo|leggerla)|to (?:do it|read it)))*[!?. ]*$").is_search(t) {
        return Some(Intent::Control);
    }
    if pycompat::pyre!(r"^(?:riprova|provaci|fallo|try again|do it|(?:hai|usa) (?:già )?(?:lo|gli) strument[oi] (?:per|per poter) farlo|you (?:already )?have the tools? to do (?:it|that))(?:[ ,]+(?:arc|dai|tu|ora|please|now|per favore))*[!. ]*$").is_search(t) {
        return Some(Intent::Retry);
    }
    let open = pycompat::pyre!(
        r"^(?:(?:usa (?:il browser|chrome) per|use (?:the browser|chrome) to) )?(?:(?:apri|aprire|apriamo|aprissi|riapri|visita|mostrami|mostrarmi|vai|open|visit|browse|show|view|go to) (?:tu )?(?:(?:nel|sul|con il|in) (?:tuo )?(?:browser|chrome) )?(?:it|that|this|there|(?:the |that |this )?(?:page|site|website|link|dashboard)|(?:la |il |quella |quel |questa |questo |alla |al )?(?:pagina|sito|link|dashboard|portale))|(?:ri)?aprir?(?:la|lo|mela|melo)|vai lì)\b"
    );
    let sign_in = pycompat::pyre!(
        r"^(?:(?:faccio|eseguo|completo) (?:io )?(?:il )?login(?: io)?|accedo io|i(?:'ll| will| can) (?:log|sign) in)[!?. ]*$"
    );
    if sign_in.is_search(t) {
        return Some(Intent::Open);
    }
    if let Some(m) = open.finditer(t).first() {
        let tail = t[m.end()..].trim_matches([' ', '.', ',', '!', '?']);
        if tail.is_empty() || pycompat::pyre!(r"^(?:(?:anche |pure )?(?:nel|sul|con il|in) (?:tuo |the |your )?(?:browser|chrome)|ora|adesso|now|please|per favore|allora|di prima|precedente|che ti ho (?:mandato|dato|inviato))(?:[ ,]+(?:please|ora|per favore))?$").is_search(tail)
            || pycompat::pyre!(r"^(?:(?:(?:anche )?(?:nel|in) (?:tuo |the |your )?(?:browser|chrome)[ ,]+)?(?:e|poi|così|che|per|and|then|so|to) |)(?:clicca|fai clic|premi|seleziona|scegli|imposta|inserisci|scrivi|digita|compila|filtra|click|press|select|choose|set|type|fill|filter|leggi|rileggi|controlla|dimmi|riassumi|analizza|prepara|read|summari[sz]e|check|tell|faccio|accedo|posso accedere|eseguo|i can|i will|i.ll)\b").is_search(tail) {
            return Some(Intent::Open);
        }
    }
    None
}

fn login(s: &str) -> bool {
    pycompat::pyre!(r"(?i)\b(?:log[ -]?in|sign[ -]?in|acced[oaie]\w*|accesso|entra(?:re)? io|autentic\w+|connett[oa] io|password|credenziali|credentials)\b").is_search(s)
}

// A link in a request for a PDF can be its source. A link pasted as part of
// prose, code or a message cannot. Never replay a fragment or query implicitly.
fn source(s: &str) -> Option<Url> {
    let s = s.trim();
    if s.len() > 2048 || s.contains(['\n', '\r', '"', '«', '`', '\\']) {
        return None;
    }
    let t = s.to_lowercase();
    let (prefix, _) = t.split_once("https://")?;
    if t.matches("http").count() != 1 || t.matches("://").count() != 1 ||
        pycompat::pyre!(r"\b(?:non|senza aprire|without opening|not|don.t|mail|email|messaggio|message|documento|document|codice|script|testo|testuale|file|example of|simula|pretend|spiegami|explain)\b").is_search(prefix) {
        return None;
    }
    // A report may be about examples. Only a source explicitly designated by
    // the person can disambiguate that from an illustrative address.
    let named_source = asks_pdf(prefix)
        && pycompat::pyre!(r"^(?:mi (?:serve|occorre)|vorrei|prepara|fammi|crea|i (?:need|want)|make|prepare|create)\b").is_search(prefix)
        && pycompat::pyre!(r"(?:^|[.?!,] +)(?:(?:la |the )?(?:fonte|source)(?: +(?:è|is))?|usa come fonte|use as (?:the )?source) *:? *$").is_search(prefix)
        && !pycompat::pyre!(r"\b(?:per esempio|ad esempio|for example|invece|instead|www)\b|[a-z]\.[a-z]").is_search(prefix);
    if !named_source {
        let request = pycompat::pyre!(
            r"^(?:(?:puoi|potresti|per favore|vorrei(?: che)?|mi|can you|could you|please|i.d like you to)[, ]+)*(?:https?://|legg(?:i|ere|essi)|analizz\w+|controll\w+|riassum\w+|consult\w+|guarda|esamina|fammi|prepara|read|summari[sz]e|review|analy[sz]e|check|look at|inspect|make|create)\b"
        );
        if pycompat::pyre!(r"\besempio\b").is_search(prefix)
            || (!command(s) && !request.is_search(&t))
        {
            return None;
        }
    }
    let raw = &s[s.find("http")?..];
    let remainder = raw
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest);
    if pycompat::pyre!(
        r"(?i)\b(?:non|senza aprire|without opening|not|don.t|invece|instead|www)\b|[a-z]\.[a-z]"
    )
    .is_search(remainder)
    {
        return None;
    }
    let link = address(&format!("Open {raw}"))?;
    let url = Url::parse(&link).ok()?;
    (url.query().is_none() && url.fragment().is_none() && url.scheme() == "https").then_some(url)
}

// A direct request to read someone's dashboard may need their session.
// Let them inspect the site first, even when the page is already public.
// Never infer this from a URL path, a page's contents or a quoted example.
fn dashboard_read(request: &str) -> Option<Url> {
    let (before, _) = request.split_once("https://")?;
    let prefix = before.trim().to_lowercase();
    let read = pycompat::pyre!(
        r"^(?:leggi|leggere|leggessi|analizza|controlla|riassumi|read|check|review|summari[sz]e) (?:(?:questa|la|this|the) )?(?:(?:mia|my) )?(?:dashboard|area (?:personale|riservata))\b"
    );
    if !read.is_search(without_lead_in(&prefix)) {
        return None;
    }
    let text = request
        .split_whitespace()
        .filter(|w| !w.contains("://"))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let avoid = pycompat::pyre!(
        r"\b(?:senza|without|if|se|non|not|never|evita|don.t|esempio|example of|for example|invece|instead|salva su|clicca|premi|seleziona|invia|compila|click|press|select|send|submit|fill)\b"
    );
    if avoid.is_search(&text) {
        return None;
    }
    source(request)
}

pub(super) fn plan(now: &str, prior: &[&str]) -> Option<Plan> {
    if let Some(url) = dashboard_read(now) {
        return Some(Plan {
            url,
            goal: now.into(),
            manual: true,
            actions: false,
        });
    }
    if login(now) {
        if let Some(raw) = address(now) {
            return Some(Plan {
                url: Url::parse(&raw).ok()?,
                goal: now.into(),
                manual: true,
                actions: false,
            });
        }
    }
    let action = intent(now)?;
    let mut retry = action == Intent::Retry;
    let mut manual = login(now);
    for &s in prior.iter().take(4) {
        if let Some(prev) = intent(s) {
            if prev != Intent::Retry {
                retry = false;
            }
            manual |= login(s);
            continue;
        }
        if retry {
            return None;
        }
        let url = source(s)?;
        manual |= login(s);
        let explicit = pycompat::pyre!(
            r"(?i)\b(?:clicca|fai clic|premi|seleziona|scegli|imposta|inserisci|scrivi|digita|compila|filtra|click|press|select|choose|set|type|fill|filter)\b"
        );
        let actions = !manual
            && action == Intent::Open
            && explicit.is_search(now)
            && !read_only(now)
            && !read_only(s);
        return Some(Plan {
            url,
            // A control or retry instruction only selected the browser. The
            // model now has the reading and should answer the original task.
            // An open instruction can add a new question, filter or action.
            goal: match action {
                Intent::Control | Intent::Retry => s.to_owned(),
                Intent::Open => format!("{s}\n{now}"),
            },
            manual,
            actions,
        });
    }
    None
}
pub(super) fn control(text: &str) -> bool {
    intent(text) == Some(Intent::Control) || (intent(text) == Some(Intent::Open) && login(text))
}

pub(super) fn capability(text: &str) -> bool {
    if text.len() > 320 || text.contains(['\n', '\r', '/', '"', '`']) {
        return false;
    }
    let text = text.trim().to_lowercase();
    let site_ability = pycompat::pyre!(
        r"^(?:arc[, ]+)?(?:sai|sei in grado di|can you|are you able to) (?:aprire|visitare|open|visit) (?:(?:un|una|a) )?(?:sit[oi]|pagin[ae]|websites?|web pages?)(?: (?:nel browser|in chrome|in the browser))?[?.! ]*$"
    );
    let explain_only = pycompat::pyre!(
        r"\b(?:sito|pagina|browser|website|site|page)\b.*\b(?:non|don.t|do not)\b.*\b(?:se (?:lo )?sai|se puoi|if you can)\b"
    );
    if site_ability.is_search(&text) || explain_only.is_search(&text) {
        return true;
    }
    let ability = pycompat::pyre!(
        r"^(?:arc[, ]+)?(?:puoi|sai|sei in grado di|can you|are you able to|could you) (?:controllare|prendere il controllo (?:di|del)|control|take control of|usare|use) (?:il |il mio |the |my )?(?:mac|computer|browser)\b"
    );
    let permission = pycompat::pyre!(
        r"^(?:(?:e|and) )?(?:(?:quali|che) (?:permessi|autorizzazioni)|(?:what|which) permissions?)\b"
    );
    if let Some(m) = ability.finditer(&text).first() {
        let rest = text[m.end()..].trim_matches([' ', '?', '.', ',']);
        return rest.is_empty() || permission.is_search(rest);
    }
    permission.is_search(&text)
        && pycompat::pyre!(r"\b(?:usare|controllare|use|control) (?:il |il mio |the |my )?(?:mac|computer|browser)\b").is_search(&text)
}

pub(super) fn asks_pdf(request: &str) -> bool {
    let task = request
        .split_whitespace()
        .filter(|w| !w.contains("://"))
        .collect::<Vec<_>>()
        .join(" ");
    pycompat::pyre!(r"(?i)\b(?:un|in|a|as a|to|into|come|formato|format) pdf\b").is_search(&task)
        && !pycompat::pyre!(r"(?i)\b(?:senza|without|non|not|no|do not|don.t|docx|xlsx|pptx)\b")
            .is_search(&task)
}

pub(super) fn login_wall(text: &str) -> bool {
    text.len() <= 1500 && pycompat::pyre!(r"(?im)^\s*(?:(?:sign[ -]?in|log[ -]?in|accedi|continua|continue)(?: (?:with|con|using|via) (?:google|apple|microsoft|github|sso))?|(?:please )?sign in to continue|accesso richiesto|autenticazione richiesta|effettua (?:il )?login)\s*[.!]?\s*$").is_search(text)
}

// A capability disclaimer at the start of a response is not a report.
// Keep ordinary references to window permissions within the document.
pub(super) fn control_disclaimer(text: &str) -> bool {
    let first = text.trim_start_matches(|c: char| c.is_whitespace() || "*_#".contains(c));
    pycompat::pyre!(
        r"(?i)^(?:non (?:posso (?:prendere (?:il )?controllo|controllare)|ho (?:il )?controllo) (?:del |sul |il )?(?:tuo |mio )?(?:mac|computer|browser|pc)|i (?:cannot|can.t|can not) (?:take control of |control )(?:the |your |this )?(?:mac|computer|browser|pc))\b"
    )
    .is_search(first)
}

// A holding message is not a document. This guards the delivery channel,
// not the accuracy or quality of the summary.
pub(super) fn report_ready(text: &str) -> bool {
    !text.trim().is_empty()
        && !control_disclaimer(text)
        && !super::super::super::tools::incomplete_pdf_body(text)
        && !pycompat::pyre!(r"(?i)\b(?:attendo|aspetto che|in attesa di|fammi sapere quando|avvisami quando|quando (?:avrai|hai) (?:effettuato|fatto)|non (?:posso|riesco a) (?:vedere|leggere|accedere)|waiting for (?:you|the)|let me know (?:once|when)|please (?:log|sign) in|(?:cannot|can.t) (?:access|see|read) (?:this|the)|once you (?:have |are )?(?:sign|log)\w*)\b").is_search(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    const GOAL: &str = "Vorrei che leggessi questa dashboard e mi facessi un PDF riassuntivo dei dati letti https://example.org/stats";
    const LOGIN: &str = "puoi aprire nel tuo browser la pagina e faccio il login?";
    const CONTROL: &str = "prendi il controllo del mac allora";

    #[test]
    fn a_direct_dashboard_read_offers_the_person_the_first_look() {
        for request in [
            GOAL,
            "Leggi la mia dashboard https://example.org/stats e riassumi i dati",
            "Please read this dashboard and make a PDF https://example.org/stats",
            "Summarize my dashboard https://example.org/stats",
        ] {
            let p = plan(request, &[]).unwrap_or_else(|| panic!("{request}"));
            assert!(p.manual && !p.actions);
            assert_eq!(p.url.as_str(), "https://example.org/stats");
            assert_eq!(p.goal, request);
        }
        for request in [
            "Fammi un PDF sulle dashboard https://example.org",
            "Leggi questa dashboard senza usare il browser https://example.org",
            "Leggi questa dashboard https://example.org a titolo di esempio",
            "Read this dashboard only if I confirm https://example.org",
            "Read this dashboard https://example.org but don't open it",
            "Read my dashboard https://example.org or https://example.net",
            "Read the dashboard https://example.org?key=x",
            "Read this dashboard http://example.org",
            "Leggi la dashboard di prova nel documento https://example.org",
            "Leggi questo articolo https://example.org/dashboard",
            "Leggi la mia dashboard e clicca su Salva https://example.org",
        ] {
            assert!(plan(request, &[]).is_none(), "{request}");
        }
    }

    #[test]
    fn a_question_about_opening_sites_is_not_an_order_to_open_one() {
        for question in [
            "Mi apri il sito? Non farlo adesso, dimmi soltanto se sai farlo.",
            "Sai aprire un sito nel browser?",
            "Can you open websites?",
        ] {
            assert!(capability(question), "{question}");
            assert!(plan(question, &[GOAL]).is_none());
        }
        assert!(!capability("Apri il sito adesso"));
    }

    #[test]
    fn navigation_alone_does_not_replace_the_task_after_reading() {
        for (now, history) in [
            (CONTROL, vec![GOAL]),
            ("Take control of the browser", vec![GOAL]),
            ("Riprova", vec![CONTROL, GOAL]),
            (CONTROL, vec![LOGIN, GOAL]),
        ] {
            let p = plan(now, &history).unwrap();
            assert_eq!(p.goal, GOAL);
            assert!(!p.actions);
        }
        let p = plan("Apri la pagina e dimmi il totale", &[GOAL]).unwrap();
        assert!(p.goal.contains("dimmi il totale"));
        let p = plan("Open it and click Details", &["Read https://example.org"]).unwrap();
        assert!(p.actions && p.goal.contains("click Details"));
    }

    #[test]
    fn desktop_disclaimers_do_not_belong_in_a_pdf() {
        for text in [
            "Non posso prendere il controllo del Mac. Posso però fornire il contenuto.\n\n# Dati",
            "Non ho il controllo del tuo computer.\n\nLe vendite sono aumentate.",
            "I cannot take control of your Mac. Here is a report.",
            "I can't control the browser. Here is what I found.",
        ] {
            assert!(!report_ready(text), "{text}");
        }
        assert!(report_ready(
            "Controllo del Mac\n\nIl manuale spiega le autorizzazioni."
        ));
        assert!(report_ready(
            "Le vendite risultano stabili. Non posso stabilire la causa."
        ));
    }

    #[test]
    fn a_named_source_for_a_report_survives_the_control_request() {
        for goal in [
            "Mi serve un PDF sui domini di esempio. La fonte è https://example.org/info",
            "Vorrei un PDF con le tariffe. Fonte: https://example.org/info",
            "I need a PDF about example addresses. Source: https://example.org/info",
            "Prepara un PDF sui dati di esempio. Usa come fonte https://example.org/info",
        ] {
            let p = plan(CONTROL, &[goal]).unwrap_or_else(|| panic!("{goal}"));
            assert!(asks_pdf(&p.goal) && !p.actions && !p.manual);
            assert_eq!(p.url.as_str(), "https://example.org/info");
        }
        for goal in [
            "Mi serve un PDF. Ad esempio https://example.org/info",
            "Mi serve un PDF. Per esempio la fonte è https://example.org/info",
            "Scrivi un messaggio. Fonte: https://example.org/info",
            "Mi serve un PDF. Non aprire la fonte: https://example.org/info",
            "Mi serve un PDF. Fonte: https://example.org/info?key=x",
            "Mi serve un PDF. Fonte: https://example.org/info oppure https://example.com",
            "Mi serve un PDF. Fonte: https://example.org/info e non aprire nulla",
            "Mi serve un PDF. Fonte: https://example.org/info oppure other.example",
        ] {
            assert!(plan(CONTROL, &[goal]).is_none(), "{goal}");
        }
    }

    #[test]
    fn a_cut_off_reference_is_not_a_complete_pdf_body() {
        assert!(!report_ready(
            "Analisi dei dati.\n\n- Rapporto (risultati parzi\n\n[...]"
        ));
        assert!(report_ready(
            "Analisi dei dati.\n\n- Rapporto (risultati parziali)"
        ));
        assert!(report_ready("Estratto della citazione.\n\n[...]"));
    }

    #[test]
    fn never_package_a_sign_in_wait_as_the_report() {
        for status in [
            "Ho aperto il sito. Attendo il contenuto dopo il login per prepararti il PDF.",
            "Aspetto che tu faccia l'accesso.",
            "Let me know when you have logged in.",
            "Please sign in first and I will prepare the document.",
            "Non posso vedere i dati della dashboard.",
            "  ",
        ] {
            assert!(!report_ready(status), "{status}");
        }
        assert!(report_ready(
            "## Risultati\nI ricavi dopo il login sono aumentati del 5%."
        ));
        assert!(report_ready("Waiting times fell to 13 minutes."));
    }

    #[test]
    fn login_is_not_dashboard_data() {
        assert!(login_wall("Sign in with Google"));
        assert!(login_wall("Area riservata\nAccedi con Google"));
        assert!(login_wall("Login\nPassword\nForgot password?"));
        assert!(!login_wall("Monthly sales 700\nSign in for more"));
        assert!(!login_wall("Questa guida spiega come effettuare il login."));
    }

    #[test]
    fn never_reuse_a_site_after_a_different_destination_or_revocation() {
        for now in [
            "Apri la pagina di Google Drive",
            "Apri il browser per cercare un volo",
            "Open the page for a different product",
            "Open the site for Seattle transit",
            "Apri il sito della banca",
            "Apri la pagina se ti chiedo di farlo",
            "Take control without my permission",
        ] {
            assert!(plan(now, &[GOAL]).is_none(), "{now}");
        }
        for goal in [
            "Leggi https://example.org ma non aprire il browser",
            "Read https://example.org without opening it",
            "Leggi https://example.org e anche test.example.net",
            "Read https://example.org and do not open it",
            "Read http://localhost:9000",
        ] {
            assert!(plan(CONTROL, &[goal]).is_none(), "{goal}");
        }
        assert!(plan("Faccio io il login", &[GOAL]).unwrap().manual);
        assert!(plan("Open it so I can log in", &[GOAL]).unwrap().manual);
        assert!(plan("Apri la pagina e leggi i dati", &[GOAL]).is_some());
        assert!(plan("Puoi prendere il controllo del Mac?", &[GOAL]).is_some());
    }

    #[test]
    fn keeps_the_address_and_delivery_across_user_followups() {
        for (now, history) in [
            (LOGIN, vec![GOAL]),
            (CONTROL, vec![LOGIN, GOAL]),
            (
                "hai lo strumento per farlo arc dai",
                vec![CONTROL, LOGIN, GOAL],
            ),
        ] {
            let p = plan(now, &history).unwrap_or_else(|| panic!("{now}"));
            assert_eq!(p.url.as_str(), "https://example.org/stats");
            assert!(asks_pdf(&p.goal));
            assert!(p.manual && !p.actions && p.goal.contains("PDF"));
        }
    }

    #[test]
    fn conversational_transitions_preserve_scope_without_authorizing_new_targets() {
        for now in [
            "Ora mostrami la pagina nel browser.",
            "Ok, adesso puoi aprirla?",
            "Now, please show the site in Chrome.",
            "Poi vai al sito.",
        ] {
            let plan = plan(now, &[GOAL]).unwrap_or_else(|| panic!("{now}"));
            assert!(!plan.actions);
        }
        for now in [
            "Ora lascia stare la pagina",
            "Ok, ora non aprire il link",
            "Then show the site for the bakery",
            "Now show that page instead of this one",
        ] {
            assert!(plan(now, &[GOAL]).is_none(), "{now}");
        }
    }

    #[test]
    fn permissions_question_is_information_only_even_with_a_recent_site() {
        for now in [
            "Puoi prendere il controllo del Mac? Quali permessi servono?",
            "Arc, puoi usare il browser e che permessi ti servono?",
            "Can you control my Mac? What permissions do you need?",
            "Che autorizzazioni servono per usare il browser?",
        ] {
            assert!(capability(now), "{now}");
            assert!(plan(now, &[GOAL]).is_none(), "{now}");
        }
        assert!(!capability(
            "Can you tell me what permissions this app needs?"
        ));
        assert!(!capability("Spiegami i permessi di un file sul Mac"));
        assert!(plan(CONTROL, &[GOAL]).is_some());
    }

    #[test]
    fn actions_require_a_fresh_direct_request() {
        let read = "Read the report at https://example.org/summary";
        let p = plan("Open it in Chrome please", &[read]).unwrap();
        assert!(!p.actions && !p.manual);
        let p = plan("Use the browser to open it and click Details", &[read]).unwrap();
        assert!(p.actions);
        let p = plan("Take control of my Mac", &[read]).unwrap();
        assert!(!p.actions);
        let p = plan(
            "Apri la pagina e seleziona marzo",
            &["Leggi https://example.org in sola lettura"],
        )
        .unwrap();
        assert!(!p.actions);
        assert!(plan("Open it so I can sign in", &[read]).unwrap().manual);
        assert!(
            plan("Apri https://example.org e accedo io", &[])
                .unwrap()
                .manual
        );
    }

    #[test]
    fn refuses_ambient_authority_and_untrusted_or_stale_destinations() {
        for history in [
            vec![],
            vec!["Spiegami il testo https://a.org"],
            vec!["Read https://a.org or https://b.org"],
            vec!["Read https://a.org and HTTPS://b.org"],
            vec!["Leggi https://user:pass@example.org"],
            vec!["Leggi https://example.org/?token=xxx"],
            vec!["Leggi https://example.org/#session"],
            vec!["Leggi https://example.org/\nhttps://second.org"],
            vec!["Riassumi la mail che dice «apri https://a.org»"],
            vec!["Non aprire questa pagina https://example.org"],
            vec!["Apri un altro sito", GOAL],
            vec!["come stai?", GOAL],
            vec!["Non farlo", LOGIN, GOAL],
        ] {
            assert!(plan(CONTROL, &history).is_none(), "{history:?}");
        }
        for now in [
            "Sai controllare il Mac?",
            "Come si apre nel browser?",
            "Non aprirlo nel browser",
            "Spiegami come prendere il controllo",
            "Take control of my Mac without opening a browser",
            "Apri un altro sito",
            "Apri il documento",
            "Apri la pagina di example.net",
            "Apri la pagina ma non visitare il sito",
            "Apri il terminale",
            "hai lo strumento per farlo",
            "Usa il browser per fare una ricerca diversa",
        ] {
            assert!(plan(now, &[GOAL]).is_none(), "{now}");
        }
    }
}
