# Instruções para agentes — DriveSync

Aplicam-se a todos os agentes de IA que modificam este repositório.

## 1. Contexto e eficiência

- Usar o código atual como fonte primária da implementação e `docs/README.md` como índice documental.
- Ler apenas arquivos, contratos e documentação relevantes à tarefa. Evitar varreduras integrais, buscas repetidas e releituras de conteúdo inalterado.
- Consultar histórico do Git e referências externas somente quando necessário.
- Reutilizar informações já obtidas durante a tarefa.
- Não criar relatórios, planejamentos ou documentos intermediários desnecessários.
- Atualizar documentos existentes em vez de duplicar conteúdo.

## 2. Escopo e segurança

- Realizar alterações pequenas, justificadas, verificáveis e restritas ao escopo solicitado.
- Preservar isolamento entre contas, credenciais, dados e segurança das operações.
- Proibir exclusão permanente de arquivos e pastas. Usar exclusivamente a lixeira; se indisponível, recusar sem fallback destrutivo.
- APIs de exclusão permanente devem manter suas assinaturas, emitir aviso e retornar erro sem executar a operação.
- Não introduzir funcionalidades, dependências ou refatorações não justificadas.
- Não sobrescrever alterações preexistentes ou de terceiros.

## 3. Retrocompatibilidade

- Não implementar retrocompatibilidade, migrações, adaptadores, aliases ou fallbacks legados sem autorização.
- Quando necessário, explicar o impacto e aguardar decisão.
- Não reconfirmar decisões já estabelecidas.
- Remover implementações substituídas dentro do escopo, preservando dados do usuário e contratos não relacionados.

## 4. Arquitetura

- Priorizar modularidade, baixo acoplamento, coesão e responsabilidade única.
- Preservar contratos entre módulos, salvo alterações autorizadas.
- Preferir `mod.rs` para organização e reexportação, `models.rs` para modelos relacionados e arquivos separados por responsabilidade.
- Evitar fragmentação excessiva, abstrações artificiais e duplicação de responsabilidades.
- Encapsular detalhes internos dos módulos e expor somente os contratos necessários aos consumidores.

## 5. Documentação e idioma

- Escrever commits, comentários, rustdoc e comentários em exemplos de código sempre em inglês.
- Usar Markdown para objetivos, tecnologias, diretrizes, responsabilidades arquiteturais, garantias globais, contratos externos e procedimentos operacionais.
- Atualizar documentação arquitetural somente quando objetivos, responsabilidades, fronteiras ou diretrizes realmente mudarem. Refatorações internas, movimentações de arquivos, correções e mudanças visuais não exigem atualização arquitetural por si só.
- Usar rustdoc junto ao código para contratos, invariantes, restrições e comportamentos não óbvios; atualizar somente quando a informação documentada mudar.
- Não replicar árvores de diretórios, assinaturas, algoritmos, estruturas de dados ou inventários de componentes em Markdown.
- Não transferir documentação redundante para rustdoc. Preferir código autoexplicativo e testes executáveis.
- Registrar histórico, motivação, refatorações e resultados de validação nos commits ou PRs.
- É proibido criar ou manter no repositório documentação de funcionalidades futuras, propostas de implementação, especificações antecipadas, roadmaps técnicos ou planos TDD de código ainda não implementado.
- Se houver solicitação para inserir esse tipo de documentação no repositório, não criar nem alterar arquivos para esse fim. Informar: “Recomenda-se registrar essa documentação em uma issue do GitHub ou em um espaço externo de planejamento, não no repositório.” Não publicar em outro local sem autorização.
- Documentar a arquitetura vigente e seus contratos efetivamente estabelecidos; não confundir diretrizes arquiteturais permanentes com planejamento de implementação futura.
- Não produzir relatórios permanentes de implementação ou validação sem solicitação explícita.
- Ler somente a documentação pertinente à tarefa. Não exigir alterações em Markdown para concluir uma tarefa.
- Preservar contratos externos e garantias de segurança; consultar referências de rustdoc apenas diante de dúvidas concretas.

## 6. Implementação

- Planejar tarefas complexas considerando módulos, dependências, riscos e critérios de aceitação.
- Implementar, validar e criar um commit por unidade lógica completa.
- Ordenar etapas para preservar compilação e funcionamento intermediário, quando possível.
- Executar testes direcionados durante a implementação e validação integrada ao final.
- Evitar repetir verificações sem alterações que justifiquem nova execução.
- Revisar código morto, duplicações, imports, dependências e artefatos temporários.
- Registrar correções independentes em commits `fix` e limpezas somente quando houver alterações reais.

## 7. Git

- Verificar `git status` antes de editar e revisar o diff antes de cada commit.
- Usar `git add` seletivo e criar commits locais automaticamente após validação.
- Usar títulos curtos no formato `type(scope): description`.
- Registrar no corpo motivação, alterações, validações executadas e limitações relevantes.
- Não reescrever histórico publicado.
- Nunca executar push, criar PR, publicar release ou modificar referências remotas sem autorização explícita.
- Se commits locais forem impossíveis, fornecer patches e mensagens sugeridas.
- Respeitar as permissões do ambiente e dos conectores.

## 8. Ambiente Rust

- Executar todas as ferramentas Rust exclusivamente no ambiente Flatpak definido em `flatpak/com.rtosta.DriveSync.Devel.yml`.
- Respeitar SDK, extensões e configurações do manifesto. Nunca utilizar ferramentas Rust do host como fallback.
- Usar Flathub para SDK e extensões, sem instalar ou atualizar componentes automaticamente.
- Utilizar remotes adicionais apenas para distribuição ou testes de instalação.
- Informar indisponibilidade do ambiente e verificações não executadas.
- Testes no SDK não comprovam integração real com provedores ou funcionamento do pacote instalado.

## 9. Validação

Para alterações Rust, executar no ambiente Flatpak:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Após consolidar e documentar os módulos envolvidos:

```sh
cargo doc --workspace --no-deps --document-private-items
cargo test --workspace --doc
```

- Adequar as verificações à natureza e ao impacto das alterações.
- Corrigir falhas relacionadas à tarefa antes de concluir.
- Testes com contas ou dados reais exigem ambiente isolado e consentimento apropriado.
- Nunca declarar sucesso de verificações não executadas.

## 10. Entrega

Informar objetivamente:

- Alterações realizadas.
- Branch e commits criados.
- Validações executadas e respectivos resultados.
- Limitações, bloqueios e pendências.
- Situação da publicação remota.

Não repetir informações já registradas nem produzir relatórios extensos sem solicitação.