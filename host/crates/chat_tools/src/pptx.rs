//! PowerPoint (.pptx). The Python tool draws editable slides with python-pptx and measures text
//! with PIL; without those libraries it refuses with `NO_PPTX`, and so does this port until the
//! slide writer is ported (the decks are not made here yet).

use crate::write::Refused;
use earendel_i18n::tr;

pub const NO_PPTX: &str = "Non ho creato il file: PowerPoint (.pptx) non è disponibile qui. Posso fare la presentazione in PDF (una pagina per diapositiva, separate da una riga [pagebreak]) o in Word (.docx).";

pub fn pptx_bytes(_text: &str, _picture: Option<&[u8]>) -> Result<Vec<u8>, Refused> {
    Err(Refused::Format(tr(NO_PPTX).to_string()))
}
