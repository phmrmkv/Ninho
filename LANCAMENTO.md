# Lançamento no Windows — checklist

O que falta para o Ninho estar impecável no Windows antes de publicar. ✅ feito e testado · 🟡 em andamento ·
⬜ a fazer · 🔑 depende do dono (conta, certificado, decisão).

## Confiança e instalação
- ✅ Atualização automática: o Ninho vê a release nova no GitHub, baixa o `.exe` certo (x64 ou x86), confere o SHA-256 e se troca sozinho (validado ponta a ponta em sandbox com servidor HTTP local, `curl` real, troca atômica e rollback em `tests/selfupdate_e2e.rs`)
- 🔑 Assinatura digital do `.exe` (sem ela o Windows mostra "O Windows protegeu o computador"): SignPath (grátis para código aberto) ou Azure Trusted Signing; o workflow `.github/workflows/release.yml` está atualizado para SignPath `@v3` com verificação `Get-AuthenticodeSignature` e guia passo a passo pronto em `docs/SIGNPATH-SETUP.md`, falta só a conta/aprovação do dono
- 🟡 Pacote no winget: manifestos da 0.6.2 (PR #479913) aguardando revisão da Microsoft em `microsoft/winget-pkgs`; manifestos da 0.7.0 já atualizados em `packaging/winget/` com schema `1.28.0` e `PrivacyUrl` (validados com `winget validate`)
- ✅ Pacote no Scoop: bucket em https://github.com/phmrmkv/scoop-ninho na versão 0.7.0 (`scoop bucket add ninho https://github.com/phmrmkv/scoop-ninho`)
- ✅ Portátil e instalável (Menu Iniciar, Aplicativos instalados, sem administrador)
- ✅ Build x64 e x86 no GitHub Actions (mais prévias Linux x64 e macOS arm64/x64 na 0.7.0), com SHA-256 de cada arquivo

## Primeira experiência
- ✅ Boas-vindas na primeira vez: idioma, pasta do Ninho e o que baixar agora (Apache, PHP e MySQL já marcados)
- ✅ Importar de XAMPP, WampServer e Laragon: sites do `htdocs`/`www` e bancos de dados (validado em sandbox realista com árvores completas de XAMPP, WampServer e Laragon, acentos/espaços, `.git` read-only e fallback de `my.ini` em `tests/importer_e2e.rs`)
- ✅ Uma única cópia aberta: abrir o Ninho de novo traz a janela que já está na bandeja (testado)
- ✅ Idioma do Windows na primeira vez (18 idiomas)

## Robustez
- ✅ Registro de falhas: se o Ninho quebrar, grava o motivo em `tmp\ninho-crash.log` e mostra onde está
- ✅ Mensagens do registro de atividade traduzidas (18 idiomas; erros técnicos de programas externos ficam como vêm)
- ✅ Verificar o ambiente (Visual C++, portas, Apache, PHP, MySQL, hosts, HTTPS, disco)
- ✅ Testes automáticos (166 passando: 141 unitários + 25 de integração E2E; 9 marcados como `ignored`) rodando localmente e no GitHub

## Acessibilidade
- ✅ Leitor de tela (AccessKit, conferido pela automação de interface do Windows: cada botão diz o que faz e em qual servidor), anel de foco no teclado, Esc fecha a janela, Ctrl+1/2/3 trocam a aba
- ✅ Contraste conferido nos temas claro e escuro

## Projeto no GitHub
- ✅ CONTRIBUTING.md (como compilar, traduzir, enviar mudanças)
- ✅ SECURITY.md (como avisar uma falha de segurança)
- ✅ CODE_OF_CONDUCT.md
- ✅ Modelos de issue (erro, ideia, tradução) e de pull request
- ✅ README pensado para busca, FEATURES.md, ROADMAP.md, CHANGELOG.md, licença MIT ou GPL-3.0
- ✅ Site oficial no ar em https://ninho.phmr.com.br (em português, inglês e espanhol, temas claro e escuro, celular, capturas da v0.7.0 e demo animada `demo.webm`/`demo.gif`)
- ✅ Código no GitHub (phmrmkv/Ninho) e releases 0.6.0, 0.6.1, 0.6.2 e 0.7.0 com x64, x86, prévias Linux/macOS e SHA256SUMS.txt
- ✅ Discussions, aviso privado de falhas e etiquetas ligados no GitHub
- ✅ Revisão de bugs do código novo: atualização só com SHA-256, importador numa cópia dos dados, reinício sem servidores órfãos
