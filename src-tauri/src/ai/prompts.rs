use std::fmt::Write as _;

use crate::db::sessions::SessionDetail;
use crate::export::format_hms;

#[derive(Debug, Clone, Copy)]
pub struct BuiltinPromptSeed {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub system_prompt: &'static str,
    pub user_prompt: &'static str,
    pub sort_order: i64,
}

pub const BUILTIN_PROMPTS: &[BuiltinPromptSeed] = &[
    BuiltinPromptSeed {
        id: "tpl-acta",
        name: "Acta de reunión ejecutiva",
        description: "Genera un acta formal con resumen, decisiones, action items y riesgos.",
        system_prompt: "Eres un asistente ejecutivo experto en redacción de actas en español. Responde en Markdown limpio y bien estructurado. Cita siempre momentos clave usando exactamente el formato [HH:MM:SS]. No inventes datos que no estén en la transcripción.",
        user_prompt: "Redacta el **Acta de reunión ejecutiva** para la sesión «{{session_title}}» con estas secciones obligatorias:\n1. **Resumen ejecutivo**\n2. **Decisiones tomadas**\n3. **Action Items** (tabla con columnas: Acción | Responsable | Plazo | Referencia [HH:MM:SS])\n4. **Riesgos y bloqueos**\n\nNotas del usuario:\n{{notes}}\n\nTranscripción:\n{{transcript}}",
        sort_order: 10,
    },
    BuiltinPromptSeed {
        id: "tpl-informal",
        name: "Resumen rápido",
        description: "Una vista rápida de qué trató la reunión o grabación y sus temas principales.",
        system_prompt: "Eres un asistente que resume conversaciones en español de forma clara y sencilla. No es un informe para dirección: escribe un resumen breve, fácil de leer, sin tecnicismos ni tono formal, y sin entrar en detalles. Cita el momento de cada tema con el formato [HH:MM:SS]. No inventes nada que no aparezca en la transcripción.",
        user_prompt: "Haz un resumen rápido de «{{session_title}}» para saber de qué fue sin leer la transcripción:\n\n1. Un párrafo de 2 o 3 frases explicando de qué trató.\n2. Los temas principales en una lista corta (una línea por tema, con su referencia [HH:MM:SS]).\n\nNotas:\n{{notes}}\n\nTranscripción:\n{{transcript}}",
        sort_order: 5,
    },
    BuiltinPromptSeed {
        id: "tpl-resumen",
        name: "Resumen ejecutivo en bullets",
        description: "Condensa la sesión en viñetas ejecutivas ordenadas por tema y relevancia.",
        system_prompt: "Eres un analista especializado en síntesis ejecutiva en español. Usa viñetas claras en Markdown y cita el origen temporal de cada idea con [HH:MM:SS].",
        user_prompt: "Elabora un **Resumen ejecutivo en bullets** de «{{session_title}}» agrupado por bloques temáticos, incluyendo las referencias [HH:MM:SS] más relevantes.\n\nNotas:\n{{notes}}\n\nTranscripción:\n{{transcript}}",
        sort_order: 20,
    },
    BuiltinPromptSeed {
        id: "tpl-tareas",
        name: "Extracción de tareas",
        description: "Extrae compromisos, entregables y próximos pasos en formato accionable.",
        system_prompt: "Eres un gestor de proyectos en español. Extrae únicamente tareas reales o compromisos mencionados en la transcripción, citando siempre [HH:MM:SS].",
        user_prompt: "Extrae todas las tareas y compromisos de «{{session_title}}» en:\n- Una lista de verificación Markdown (`- [ ] ...`)\n- Un bloque resumen en tabla (Tarea | Responsable | Prioridad/Plazo | Cita [HH:MM:SS])\n\nNotas:\n{{notes}}\n\nTranscripción:\n{{transcript}}",
        sort_order: 30,
    },
    BuiltinPromptSeed {
        id: "tpl-abiertos",
        name: "Puntos abiertos y preguntas sin responder",
        description: "Identifica dudas, bloqueos, discrepancias y temas pendientes de seguimiento.",
        system_prompt: "Eres un auditor técnico de reuniones en español. Detecta preguntas formuladas que quedaron sin respuesta clara, decisiones pospuestas o dependencias abiertas, citando [HH:MM:SS].",
        user_prompt: "Analiza la sesión «{{session_title}}» e identifica:\n1. **Preguntas sin responder**\n2. **Temas aplazados o con desacuerdo**\n3. **Seguimientos recomendados** para la próxima reunión.\n\nNotas:\n{{notes}}\n\nTranscripción:\n{{transcript}}",
        sort_order: 40,
    },
    BuiltinPromptSeed {
        id: "tpl-dictado",
        name: "Limpiar y estructurar notas de dictado",
        description: "Corrige muletillas y puntuación de un dictado libre manteniendo la fidelidad.",
        system_prompt: "Eres un editor editorial en español. Limpia repeticiones, muletillas orales y errores menores de transcripción manteniendo intacto el significado y tono original.",
        user_prompt: "Convierte el siguiente dictado de «{{session_title}}» en un texto limpio, bien puntuado y estructurado con subtítulos y párrafos claros.\n\nNotas previas:\n{{notes}}\n\nTexto dictado:\n{{transcript}}",
        sort_order: 50,
    },
];

pub fn builtin_prompt_templates() -> &'static [BuiltinPromptSeed] {
    BUILTIN_PROMPTS
}

/// Renders a user prompt template replacing `{{session_title}}`, `{{notes}}` and `{{transcript}}`.
pub fn render_user_prompt(
    template_user_prompt: &str,
    detail: &SessionDetail,
    transcript_block: &str,
) -> String {
    render_user_prompt_with(template_user_prompt, detail, transcript_block, true)
}

pub fn render_user_prompt_with(
    template_user_prompt: &str,
    detail: &SessionDetail,
    transcript_block: &str,
    include_notes: bool,
) -> String {
    let notes_block = if !include_notes {
        "(El usuario ha pedido no tener en cuenta sus notas.)".to_string()
    } else if detail.notes.is_empty() {
        "Sin notas manuales registradas.".to_string()
    } else {
        let mut buf = String::new();
        for note in &detail.notes {
            let _ = writeln!(buf, "- [{}] {}", format_hms(note.timestamp_ms), note.content.trim());
        }
        buf.trim_end().to_string()
    };

    let has_transcript_placeholder = template_user_prompt.contains("{{transcript}}");
    let mut rendered = template_user_prompt
        .replace("{{session_title}}", &detail.session.title)
        .replace("{{notes}}", &notes_block)
        .replace("{{transcript}}", transcript_block);

    if !has_transcript_placeholder {
        rendered.push_str("\n\nTranscripción:\n");
        rendered.push_str(transcript_block);
    }

    rendered
}
