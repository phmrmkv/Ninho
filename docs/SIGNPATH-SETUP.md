# Configuração da assinatura digital (SignPath Foundation)

Guia passo a passo para cadastrar o **Ninho** no plano gratuito de código aberto da **SignPath Foundation**, configurar o projeto na **SignPath.io** e ativar a assinatura automática dos executáveis `Ninho-x64.exe` e `Ninho-x86.exe` no GitHub Actions.

---

## O que já está pronto no repositório

Antes de preencher o formulário, o repositório já cumpre todos os requisitos públicos da SignPath Foundation:

- **Política de Code Signing:** [README.md#code-signing-policy](https://github.com/phmrmkv/Ninho#code-signing-policy) (atribuição obrigatória da SignPath.io e SignPath Foundation + papéis `Committers and reviewers` e `Approvers`).
- **Política de Privacidade:** [README.md#privacy](https://github.com/phmrmkv/Ninho#privacy) (frase padrão exigida pela SignPath + detalhamento das conexões opcionais e ausência de telemetria).
- **Política de Segurança e Integridade de Releases:** [SECURITY.md](../SECURITY.md) (build exclusivo em CI público, aprovação manual, MFA, verificação de SHA-256 e Authenticode).
- **Licença Open Source aprovada pela OSI (sem dual-licensing comercial):** `MIT OR GPL-3.0-only` ([LICENSE](../LICENSE), [LICENSE-MIT](../LICENSE-MIT), [LICENSE-GPL-3.0](../LICENSE-GPL-3.0)).
- **Workflow de release pronto para SignPath:** [`.github/workflows/release.yml`](../.github/workflows/release.yml) usando `signpath/github-action-submit-signing-request@v3`, com verificação automática de assinatura Authenticode (`Get-AuthenticodeSignature`) e geração do `SHA256SUMS.txt` somente a partir dos `.exe` assinados.
- **Releases já publicadas no formato final:** `Ninho-x64.exe` e `Ninho-x86.exe` em [Releases](https://github.com/phmrmkv/Ninho/releases).

### Confira antes de enviar o pedido

- [ ] **MFA (autenticação em dois fatores) ativo** na conta GitHub `phmrmkv` (obrigatório pela SignPath Foundation).
- [ ] **Revisão de PRs externos** mantida na branch `main` (nenhum PR externo mesclado sem revisão do mantenedor).
- [ ] **E-mail acessível** para responder eventuais perguntas da equipe da SignPath Foundation durante a avaliação.

---

## Passo 1 — Solicitar o plano OSS gratuito na SignPath Foundation

1. Acesse [https://signpath.org/](https://signpath.org/) e clique em **Apply** (ou no link de inscrição para projetos Open Source).
2. Preencha o formulário usando os dados e textos prontos em inglês abaixo.

### Dados e textos prontos para colar no formulário

- **Project Name:**
  ```text
  Ninho
  ```

- **Project Website / Homepage:**
  ```text
  https://ninho.phmr.com.br/
  ```

- **Source Code Repository URL:**
  ```text
  https://github.com/phmrmkv/Ninho
  ```

- **Download / Releases Page URL:**
  ```text
  https://github.com/phmrmkv/Ninho/releases
  ```

- **Code Signing Policy URL:**
  ```text
  https://github.com/phmrmkv/Ninho#code-signing-policy
  ```

- **Privacy Policy URL:**
  ```text
  https://github.com/phmrmkv/Ninho#privacy
  ```

- **Security Policy URL:**
  ```text
  https://github.com/phmrmkv/Ninho/blob/main/SECURITY.md
  ```

- **License:**
  ```text
  MIT OR GPL-3.0-only (dual-licensed solely under two OSI-approved open source licenses, with no commercial or proprietary license)
  ```
  > **Importante:** deixe explícito que o "dual-licensed" do Ninho é apenas entre **MIT** e **GPL-3.0-only** (ambas aprovadas pela OSI, padrão do ecossistema Rust), sem nenhuma licença comercial ou código fechado.

- **Project Description (copie e cole):**
  ```text
  Ninho is a free, open-source, portable local development server control panel for Windows written in Rust (a modern alternative to XAMPP, WampServer and Laragon). It ships as a single standalone executable (Ninho-x64.exe for 64-bit Windows and Ninho-x86.exe for 32-bit Windows) with no installer required, allowing developers to download official server builds (Apache, PHP, MySQL, MariaDB, PostgreSQL, Node.js, Redis, Mailpit, Nginx, Caddy) and manage local sites, ports, databases and logs from one control panel.
  ```

- **Build System & CI Workflow URL:**
  ```text
  GitHub Actions (GitHub-hosted windows-latest runners): https://github.com/phmrmkv/Ninho/blob/main/.github/workflows/release.yml
  ```

- **Artifacts to be Signed:**
  ```text
  Ninho-x64.exe (Windows x86_64 portable executable) and Ninho-x86.exe (Windows x86 32-bit portable executable), built directly from tagged releases (v*) on GitHub Actions.
  ```

- **Team Roles (Committers, Reviewers and Approvers):**
  ```text
  Committers and reviewers: phmrmkv (https://github.com/phmrmkv)
  Approvers: phmrmkv (https://github.com/phmrmkv)
  MFA is enabled on GitHub and will be enabled on SignPath. Every release signing request requires manual approval in SignPath.
  ```

- **Se o formulário perguntar sobre conexões de rede / privacidade (copie e cole):**
  ```text
  Ninho collects no telemetry, no usage analytics, no crash uploads and no user identifiers. Crashes are written only locally to tmp\ninho-crash.log. Network requests are strictly limited to: (1) checking GitHub Releases for newer versions of Ninho on startup (clearly disclosed in the Privacy section and toggleable in Preferences), (2) downloading official server binaries when explicitly triggered by the user in "Download and update", and (3) starting an optional Cloudflare quick tunnel only when the user explicitly clicks "Share link".
  ```

3. Envie o formulário e aguarde o e-mail de aprovação da SignPath Foundation (normalmente leva alguns dias úteis).

---

## Passo 2 — Configurar a organização na SignPath.io (após aprovação)

Assim que receber o convite/aprovação da SignPath Foundation:

1. **Crie sua conta e ative o MFA** na SignPath.io (obrigatório).
2. **Anote o Organization ID:**
   - No painel da SignPath, acesse **Settings > Organization** e copie o **Organization ID** (formato GUID, ex.: `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`).
   - Esse valor será cadastrado no GitHub como a variável **`SIGNPATH_ORGANIZATION_ID`**.
3. **Instale o SignPath GitHub App:**
   - Na SignPath, conecte a integração com o GitHub instalando o **SignPath GitHub App** na conta `phmrmkv` com acesso ao repositório **`phmrmkv/Ninho`**.
   - Esse passo é obrigatório para o `signpath/github-action-submit-signing-request@v3` validar a procedência do workflow.
4. **Configure o Trusted Build System:**
   - Em **Settings > Build Systems**, adicione o sistema pré-definido **`GitHub.com`** à sua organização.
5. **Crie o Projeto, a Artifact Configuration e a Signing Policy usando exatamente os slugs abaixo:**

| Campo no SignPath | Slug exato (obrigatório) | Observação |
|---|---|---|
| **Project slug** | `ninho` | Vinculado ao repositório `https://github.com/phmrmkv/Ninho` e ao Trusted Build System `GitHub.com` |
| **Signing policy slug** | `release-signing` | Certificado da SignPath Foundation, com **aprovação manual obrigatória** (`phmrmkv`) |
| **Artifact configuration slug** | `exe` | Formato `<zip-file>` contendo `Ninho-*.exe` (XML abaixo) |

> **Atenção:** o arquivo [`.github/workflows/release.yml`](../.github/workflows/release.yml) referencia exatamente `project-slug: ninho`, `signing-policy-slug: release-signing` e `artifact-configuration-slug: exe`. Não altere esses slugs (nem letras maiúsculas/minúsculas).

### XML exato da Artifact Configuration (`exe`)

Na página do projeto `ninho`, em **Artifact Configurations**, crie uma configuração com slug **`exe`** e cole exatamente este XML:

```xml
<?xml version="1.0" encoding="utf-8"?>
<artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
  <zip-file>
    <pe-file path="Ninho-*.exe" min-matches="1" max-matches="1">
      <authenticode-sign/>
    </pe-file>
  </zip-file>
</artifact-configuration>
```

**Por que `<zip-file>`?** O `actions/upload-artifact@v4` sempre envia o executável dentro de um pacote `.zip` (um job envia `Ninho-x64.exe` e o outro envia `Ninho-x86.exe`). O padrão `Ninho-*.exe` com `min-matches="1" max-matches="1"` garante que exatamente um executável do Ninho seja assinado em cada pedido. Ao terminar, a action `signpath/github-action-submit-signing-request@v3` baixa e descompacta automaticamente o arquivo assinado na pasta `signed/`.

### Configuração da Signing Policy (`release-signing`)

Na página do projeto `ninho`, em **Signing Policies**, crie (ou ajuste) a política com slug **`release-signing`**:

- **Certificate:** certificado OSS emitido pela SignPath Foundation para o projeto.
- **Artifact configuration:** `exe`.
- **Approval:** **Manual approval** com pelo menos 1 aprovador (`phmrmkv`).
- **Build system / Origin restriction:** `GitHub.com`, repositório `phmrmkv/Ninho`, workflow `.github/workflows/release.yml` (tags `v*`).

### Gerar o API Token para o GitHub Actions

1. Na SignPath, crie um usuário de CI dedicado (ex.: `github-actions-ninho`) com permissão **apenas de Submitter** na política `release-signing` do projeto `ninho` (**não** dê permissão de Approver ou Admin ao usuário de CI).
2. Gere o **API Token** desse usuário de CI e copie o valor.
   - Esse valor será cadastrado no GitHub como o segredo **`SIGNPATH_API_TOKEN`**.

---

## Passo 3 — Cadastrar segredo e variável no GitHub

No repositório **`phmrmkv/Ninho`**, abra **Settings > Secrets and variables > Actions**.

> **Ordem recomendada:** cadastre **primeiro o segredo** (`SIGNPATH_API_TOKEN`) e **por último a variável** (`SIGNPATH_ORGANIZATION_ID`). O workflow usa a presença de `SIGNPATH_ORGANIZATION_ID` para ligar a assinatura; se a variável existir sem o token, a próxima release falhará de propósito em vez de publicar binários sem assinatura.

1. Na aba **Secrets > Repository secrets**, clique em **New repository secret**:
   - **Name:** `SIGNPATH_API_TOKEN`
   - **Secret:** cole o API Token do usuário de CI da SignPath.

2. Na aba **Variables > Repository variables**, clique em **New repository variable**:
   - **Name:** `SIGNPATH_ORGANIZATION_ID`
   - **Value:** cole o Organization ID (GUID) da SignPath, sem espaços no começo ou no fim.

---

## Passo 4 — Fluxo de uma release assinada e verificação

Depois que `SIGNPATH_API_TOKEN` e `SIGNPATH_ORGANIZATION_ID` estiverem cadastrados, toda tag `v*` (por exemplo `v0.7.1` ou `v0.8.0`) executará automaticamente:

1. O job **`build`** compila **`Ninho-x64.exe`** e **`Ninho-x86.exe`** no `windows-latest`.
2. Cada arquitetura sobe o executável temporário `unsigned-Ninho-<arch>.exe` (retido por 1 dia) e envia o pedido de assinatura para a SignPath, aguardando até **60 minutos** (`wait-for-completion-timeout-in-seconds: 3600`).
3. **Sua ação manual:** abra o painel da SignPath em **Signing Requests**, confira os **2 pedidos** (`Ninho-x64.exe` e `Ninho-x86.exe`, validando tag, commit e origem do workflow) e clique em **Approve** em ambos.
4. Assim que aprovados, o passo **Use and verify signed exe**:
   - localiza o `.exe` assinado em `signed/`;
   - confere com `Get-AuthenticodeSignature` que o certificado existe e está com status **`Valid`**;
   - confirma que o SHA-256 mudou em relação ao executável não assinado;
   - substitui o arquivo local pelo `.exe` assinado e sobe o artefato final `release-Ninho-<arch>.exe`.
5. O job **`release`** baixa **somente** `pattern: release-*` (nunca `unsigned-*`), calcula `SHA256SUMS.txt` a partir dos executáveis já assinados e publica a GitHub Release.

### Conferência local no Windows (após a release sair)

Baixe `Ninho-x64.exe`, `Ninho-x86.exe` e `SHA256SUMS.txt` da release e rode no PowerShell:

```powershell
Get-AuthenticodeSignature .\Ninho-x64.exe | Format-List Status, StatusMessage, SignerCertificate, TimeStamperCertificate
Get-AuthenticodeSignature .\Ninho-x86.exe | Format-List Status, StatusMessage, SignerCertificate, TimeStamperCertificate
Get-FileHash .\Ninho-x64.exe, .\Ninho-x86.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

Resultado esperado:
- `Status` igual a `Valid` nos dois arquivos.
- `SignerCertificate` emitido para a **SignPath Foundation** (com `TimeStamperCertificate` preenchido).
- Os hashes de `Get-FileHash` batendo exatamente com os hashes em `SHA256SUMS.txt`.

---

## Resolução rápida de problemas

- **Timeout na aprovação (passou de 60 minutos):** os jobs do `build` falham sem publicar nada. Clique em **Re-run failed jobs** no GitHub Actions e aprove os pedidos na SignPath dentro de 1 hora.
- **Erro de origem / permissão na SignPath:** confirme que o **SignPath GitHub App** está instalado em `phmrmkv/Ninho`, que o Trusted Build System `GitHub.com` está vinculado ao projeto `ninho` e que o workflow `.github/workflows/release.yml` tem `actions: read` (já configurado).
- **Erro de Artifact Configuration:** confira se o slug na SignPath é exatamente `exe` e se o XML usa `<zip-file>` com `<pe-file path="Ninho-*.exe" min-matches="1" max-matches="1">`.
- **Quero publicar uma release de emergência sem assinatura:** remova temporariamente a variável `SIGNPATH_ORGANIZATION_ID` (não precisa apagar o segredo `SIGNPATH_API_TOKEN`); o workflow volta ao modo sem assinatura até a variável ser recriada.
