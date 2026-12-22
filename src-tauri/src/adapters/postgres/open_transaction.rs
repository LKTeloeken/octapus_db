//! Uma conexão nunca volta ao pool dentro de uma transação.
//!
//! Cada execução do editor pega uma conexão qualquer do pool. Um `BEGIN`
//! rodado sozinho deixaria a transação aberta numa conexão que a próxima
//! execução — desta ou de outra aba — pode ou não receber: o `UPDATE` seguinte
//! seria gravado na hora por outra conexão, e o `ROLLBACK` não desfaria nada.

use std::ops::Deref;

use deadpool_postgres::Object;
use tokio_postgres::error::SqlState;
use tokio_postgres::SimpleQueryMessage;

use crate::error::Error;

/// O texto pode deixar uma transação aberta? Só um `BEGIN` ou `START
/// TRANSACTION` abre uma, então basta procurar as palavras soltas. O engano
/// possível é para o lado seguro (um `BEGIN` de PL/pgSQL, uma coluna `start`)
/// e custa uma ida e volta a mais; consulta comum não paga nada.
pub fn may_open_transaction(sql: &str) -> bool {
    sql.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word.eq_ignore_ascii_case("begin") || word.eq_ignore_ascii_case("start"))
}

pub fn left_open_error() -> Error {
    Error::External(
        "A transação aberta por este texto não foi encerrada, e o que ela fez foi desfeito: \
         nada dela foi gravado. Cada execução usa uma conexão própria, então BEGIN … COMMIT \
         (ou ROLLBACK) precisa ser executado de uma vez só, no mesmo texto."
            .into(),
    )
}

/// Conexão do pool que pode estar no meio de uma transação do usuário. Até o
/// [`close`](Self::close) confirmar que não está, soltá-la fecha a conexão em
/// vez de devolvê-la — vale para erro, cancelamento e execução abandonada no
/// meio, e o servidor desfaz a transação.
pub struct GuardedClient {
    client: Option<Object>,
    unsafe_to_return: bool,
}

impl GuardedClient {
    pub fn new(client: Object, may_open_transaction: bool) -> Self {
        Self {
            client: Some(client),
            unsafe_to_return: may_open_transaction,
        }
    }

    /// Encerra a transação que o texto do usuário tenha deixado aberta. Devolve
    /// se havia uma. Sem `BEGIN` no texto, não vai ao banco.
    pub async fn close(&mut self) -> bool {
        if !self.unsafe_to_return {
            return false;
        }

        let mut state = self.in_transaction().await;
        if state.is_none() {
            // Um cancelamento atrasado pode acertar esta consulta em vez da do
            // usuário: a segunda responde
            state = self.in_transaction().await;
        }

        // Sem resposta ou com o ROLLBACK recusado, a conexão segue marcada e é
        // fechada no Drop
        self.unsafe_to_return = match state {
            Some(false) => false,
            Some(true) => self.batch_execute("ROLLBACK").await.is_err(),
            None => true,
        };
        state == Some(true)
    }

    /// A conexão está dentro de uma transação? `None` se não deu para saber.
    ///
    /// `now()` é o início da transação; fora de uma, é o da própria mensagem.
    /// O protocolo tem que ser o simples: o estendido manda a consulta em mais
    /// de uma mensagem, e os dois horários nunca coincidiriam.
    async fn in_transaction(&self) -> Option<bool> {
        let probe = self
            .simple_query("SELECT pg_catalog.now() <> pg_catalog.statement_timestamp()")
            .await;
        match probe {
            Ok(messages) => messages.iter().find_map(|message| match message {
                SimpleQueryMessage::Row(row) => row.get(0).map(|value| value == "t"),
                _ => None,
            }),
            // Transação abortada: recusa tudo até o ROLLBACK
            Err(error) if error.code() == Some(&SqlState::IN_FAILED_SQL_TRANSACTION) => Some(true),
            Err(_) => None,
        }
    }
}

impl Deref for GuardedClient {
    type Target = Object;

    fn deref(&self) -> &Object {
        self.client.as_ref().expect("a conexão só sai no Drop")
    }
}

impl Drop for GuardedClient {
    fn drop(&mut self) {
        if let Some(client) = self.client.take().filter(|_| self.unsafe_to_return) {
            // Fora do pool, soltar o cliente fecha a conexão
            drop(Object::take(client));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_begin_and_start_can_open_a_transaction() {
        for sql in [
            "BEGIN",
            "begin;update t set a = 1",
            "START TRANSACTION",
            "select 1;/* x */Begin",
            "COMMIT;BEGIN--fim",
        ] {
            assert!(may_open_transaction(sql), "{sql}");
        }
        for sql in [
            "SELECT * FROM t",
            "UPDATE t SET begin_at = now(), start_date = now()",
            "COMMIT",
            "SELECT 'começo do beginning'",
        ] {
            assert!(!may_open_transaction(sql), "{sql}");
        }
    }
}
