//! A gravação pela grade mira linhas pela chave primária: cada edição ou
//! remoção tem que atingir exatamente uma. Zero é a linha que já não existe
//! (outra pessoa a removeu ou mudou a chave); mais de uma, uma chave que não
//! identifica. Nos dois casos dizer "salvo" seria mentira.

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy)]
pub enum RowWrite {
    Update,
    Delete,
}

/// Erro se a escrita não atingiu exatamente uma linha. Quem chama está numa
/// transação e a desfaz ao devolver o erro.
pub fn expect_one_row(
    write: RowWrite,
    affected: u64,
    pk_columns: &[String],
    pk_values: &[Option<String>],
) -> Result<()> {
    check(write, affected, pk_columns, pk_values, "Nada foi gravado")
}

/// O mesmo sem transação (MongoDB fora de um replica set): o que já foi
/// gravado antes desta linha não tem como ser desfeito, e a mensagem diz isso.
pub fn expect_one_row_without_transaction(
    write: RowWrite,
    affected: u64,
    pk_columns: &[String],
    pk_values: &[Option<String>],
) -> Result<()> {
    check(
        write,
        affected,
        pk_columns,
        pk_values,
        "O salvamento parou no meio, e o que veio antes já foi gravado (este servidor não tem transações)",
    )
}

fn check(
    write: RowWrite,
    affected: u64,
    pk_columns: &[String],
    pk_values: &[Option<String>],
    outcome: &str,
) -> Result<()> {
    if affected == 1 {
        return Ok(());
    }

    let (action, participle) = match write {
        RowWrite::Update => ("editar", "alterada"),
        RowWrite::Delete => ("remover", "removida"),
    };
    let key = pk_columns
        .iter()
        .zip(pk_values)
        .map(|(column, value)| format!("{column} = {}", value.as_deref().unwrap_or("NULL")))
        .collect::<Vec<_>>()
        .join(", ");

    Err(Error::External(if affected == 0 {
        format!(
            "{outcome}: a linha que você tentou {action} ({key}) não foi encontrada. \
             Ela pode ter sido alterada ou removida por outra pessoa. Recarregue os dados e tente de novo."
        )
    } else {
        format!(
            "{outcome}: {affected} linhas têm a chave {key}, e só uma deveria ser {participle}. \
             Recarregue os dados e confira a chave primária da tabela."
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_single_row_is_a_successful_write() {
        let columns = ["id".to_string(), "tenant".to_string()];
        let values = [Some("5".to_string()), None];
        let write = |affected| expect_one_row(RowWrite::Delete, affected, &columns, &values);

        assert!(write(1).is_ok());
        let missing = write(0).unwrap_err().to_string();
        assert!(missing.starts_with("Nada foi gravado"), "{missing}");
        assert!(missing.contains("remover (id = 5, tenant = NULL)"), "{missing}");
        assert!(write(2).unwrap_err().to_string().contains("2 linhas têm a chave"));
    }
}
