//! General's Control with an agent card and its Agent setup sheet, kept in
//! their own table so the main, French, Portuguese, Russian, Hungarian, and
//! Turkish tables stay under the source cap. The sheet's rows also say what
//! the Annotate pane's Agents section says ([`super::agents`]).
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Control with an agent", ["Steruj za pomocą agenta", "用助手控制", "エージェントで操作", "Mit einem Agenten steuern", "Controla con un agente", "Керуйте за допомогою агента"]),
    ("Install CLI & skill", ["Zainstaluj CLI i umiejętność", "安装命令行工具和技能", "CLI とスキルをインストール", "CLI & Skill installieren", "Instalar CLI y habilidad", "Встановити CLI і навичку"]),
    ("Install CLI", ["Zainstaluj CLI", "安装命令行工具", "CLI をインストール", "CLI installieren", "Instalar CLI", "Встановити CLI"]),
    ("Install skill", ["Zainstaluj umiejętność", "安装技能", "スキルをインストール", "Skill installieren", "Instalar habilidad", "Встановити навичку"]),
    ("Update skill", ["Zaktualizuj umiejętność", "更新技能", "スキルを更新", "Skill aktualisieren", "Actualizar habilidad", "Оновити навичку"]),
    ("Manage…", ["Zarządzaj…", "管理…", "管理…", "Verwalten…", "Gestionar…", "Керувати…"]),
    ("Ready · 1 agent", ["Gotowe · 1 agent", "就绪 · 1 个助手", "準備完了 · 1 件のエージェント", "Bereit · 1 Agent", "Listo · 1 agente", "Готово · 1 агент"]),
    ("Ready · {} agents", ["Gotowe · agenci: {}", "就绪 · {} 个助手", "準備完了 · {} 件のエージェント", "Bereit · {} Agenten", "Listo · {} agentes", "Готово · агентів: {}"]),
    ("CLI ready", ["CLI gotowe", "命令行工具已就绪", "CLI 準備完了", "CLI bereit", "CLI lista", "CLI готовий"]),
    ("Teach me about Hex and help me configure it", ["Opowiedz mi o Hex i pomóż mi go skonfigurować", "教我使用 Hex 并帮我配置", "Hex について教えて、設定を手伝って", "Erkläre mir Hex und hilf mir beim Einrichten", "Enséñame Hex y ayúdame a configurarlo", "Розкажи мені про Hex і допоможи його налаштувати"]),
    ("Copies agent instructions with anoma.ly/hex/skill.md", ["Kopiuje instrukcje dla agenta z anoma.ly/hex/skill.md", "复制带有 anoma.ly/hex/skill.md 的助手指令", "anoma.ly/hex/skill.md を含むエージェント向けの指示をコピーします", "Kopiert Anweisungen für den Agenten mit anoma.ly/hex/skill.md", "Copia instrucciones para el agente con anoma.ly/hex/skill.md", "Копіює інструкції для агента з anoma.ly/hex/skill.md"]),
    ("Find misheard words in my history and add them to Vocabulary", ["Znajdź źle usłyszane słowa w mojej historii i dodaj je do Słownictwa", "在我的历史记录中找出听错的词并加入词汇表", "履歴から聞き間違えた言葉を見つけて語彙に追加して", "Finde falsch verstandene Wörter in meinem Verlauf und füge sie dem Vokabular hinzu", "Busca palabras mal entendidas en mi historial y añádelas al Vocabulario", "Знайди неправильно почуті слова в моїй історії та додай їх до Словника"]),
    ("Summarize my last meeting", ["Podsumuj moje ostatnie spotkanie", "总结我上一次会议", "前回の会議を要約して", "Fasse meine letzte Besprechung zusammen", "Resume mi última reunión", "Підсумуй мою останню зустріч"]),
    ("Copies a prompt for your agent", ["Kopiuje prompt dla Twojego agenta", "复制给助手的提示词", "エージェント向けのプロンプトをコピーします", "Kopiert einen Prompt für deinen Agenten", "Copia un prompt para tu agente", "Копіює промпт для вашого агента"]),
    ("Agent setup", ["Konfiguracja agentów", "助手设置", "エージェントの設定", "Agenten einrichten", "Configuración de agentes", "Налаштування агентів"]),
    ("Hex skill", ["Umiejętność Hex", "Hex 技能", "Hex スキル", "Hex-Skill", "Habilidad Hex", "Навичка Hex"]),
    ("MCP for Claude Desktop & Cursor", ["MCP dla Claude Desktop i Cursor", "适用于 Claude Desktop 和 Cursor 的 MCP", "Claude Desktop と Cursor 向けの MCP", "MCP für Claude Desktop & Cursor", "MCP para Claude Desktop y Cursor", "MCP для Claude Desktop і Cursor"]),
    ("Read-only meetings for apps without a shell", ["Spotkania tylko do odczytu dla aplikacji bez powłoki", "供没有命令行的应用只读访问会议", "シェルのないアプリ向けの読み取り専用の会議", "Besprechungen schreibgeschützt für Apps ohne Shell", "Reuniones de solo lectura para apps sin terminal", "Зустрічі лише для читання для програм без оболонки"]),
    ("Let your coding agents control Hex", ["Pozwól agentom kodującym sterować Hex", "让你的编程助手控制 Hex", "コーディングエージェントから Hex を操作できるようにします", "Lass deine Coding-Agenten Hex steuern", "Deja que tus agentes de programación controlen Hex", "Дозвольте агентам для програмування керувати Hex"]),
    ("Install all", ["Zainstaluj wszystko", "全部安装", "すべてインストール", "Alle installieren", "Instalar todo", "Встановити все"]),
    ("Update all", ["Zaktualizuj wszystko", "全部更新", "すべて更新", "Alle aktualisieren", "Actualizar todo", "Оновити все"]),
];

/// Brazilian Portuguese, for the strings above.
#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Control with an agent", "Controle com um agente"),
    ("Install CLI & skill", "Instalar CLI e habilidade"),
    ("Install CLI", "Instalar CLI"),
    ("Install skill", "Instalar habilidade"),
    ("Update skill", "Atualizar habilidade"),
    ("Manage…", "Gerenciar…"),
    ("Ready · 1 agent", "Pronto · 1 agente"),
    ("Ready · {} agents", "Pronto · {} agentes"),
    ("CLI ready", "CLI pronta"),
    ("Teach me about Hex and help me configure it", "Me ensine sobre o Hex e me ajude a configurá-lo"),
    ("Copies agent instructions with anoma.ly/hex/skill.md", "Copia instruções para o agente com anoma.ly/hex/skill.md"),
    ("Find misheard words in my history and add them to Vocabulary", "Encontre palavras mal entendidas no meu histórico e adicione-as ao Vocabulário"),
    ("Summarize my last meeting", "Resuma minha última reunião"),
    ("Copies a prompt for your agent", "Copia um prompt para o seu agente"),
    ("Agent setup", "Configuração de agentes"),
    ("Hex skill", "Habilidade Hex"),
    ("MCP for Claude Desktop & Cursor", "MCP para Claude Desktop e Cursor"),
    ("Read-only meetings for apps without a shell", "Reuniões somente leitura para apps sem terminal"),
    ("Let your coding agents control Hex", "Deixe seus agentes de programação controlarem o Hex"),
    ("Install all", "Instalar tudo"),
    ("Update all", "Atualizar tudo"),
];

/// French, for the strings above.
#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Control with an agent", "Contrôler avec un agent"),
    ("Install CLI & skill", "Installer la CLI et la compétence"),
    ("Install CLI", "Installer la CLI"),
    ("Install skill", "Installer la compétence"),
    ("Update skill", "Mettre à jour la compétence"),
    ("Manage…", "Gérer…"),
    ("Ready · 1 agent", "Prêt · 1 agent"),
    ("Ready · {} agents", "Prêt · {} agents"),
    ("CLI ready", "CLI prête"),
    ("Teach me about Hex and help me configure it", "Explique-moi Hex et aide-moi à le configurer"),
    ("Copies agent instructions with anoma.ly/hex/skill.md", "Copie des instructions pour l’agent avec anoma.ly/hex/skill.md"),
    ("Find misheard words in my history and add them to Vocabulary", "Trouve les mots mal compris dans mon historique et ajoute-les au Vocabulaire"),
    ("Summarize my last meeting", "Résume ma dernière réunion"),
    ("Copies a prompt for your agent", "Copie un prompt pour votre agent"),
    ("Agent setup", "Configuration des agents"),
    ("Hex skill", "Compétence Hex"),
    ("MCP for Claude Desktop & Cursor", "MCP pour Claude Desktop et Cursor"),
    ("Read-only meetings for apps without a shell", "Réunions en lecture seule pour les apps sans terminal"),
    ("Let your coding agents control Hex", "Laissez vos agents de code contrôler Hex"),
    ("Install all", "Tout installer"),
    ("Update all", "Tout mettre à jour"),
];

/// Russian, for the strings above.
#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Control with an agent", "Управление через агента"),
    ("Install CLI & skill", "Установить CLI и навык"),
    ("Install CLI", "Установить CLI"),
    ("Install skill", "Установить навык"),
    ("Update skill", "Обновить навык"),
    ("Manage…", "Управлять…"),
    ("Ready · 1 agent", "Готово · 1 агент"),
    ("Ready · {} agents", "Готово · агентов: {}"),
    ("CLI ready", "CLI готов"),
    ("Teach me about Hex and help me configure it", "Расскажи мне о Hex и помоги его настроить"),
    ("Copies agent instructions with anoma.ly/hex/skill.md", "Копирует инструкции для агента с anoma.ly/hex/skill.md"),
    ("Find misheard words in my history and add them to Vocabulary", "Найди неверно расслышанные слова в моей истории и добавь их в Словарь"),
    ("Summarize my last meeting", "Подведи итоги моей последней встречи"),
    ("Copies a prompt for your agent", "Копирует промпт для вашего агента"),
    ("Agent setup", "Настройка агентов"),
    ("Hex skill", "Навык Hex"),
    ("MCP for Claude Desktop & Cursor", "MCP для Claude Desktop и Cursor"),
    ("Read-only meetings for apps without a shell", "Встречи только для чтения для приложений без оболочки"),
    ("Let your coding agents control Hex", "Позвольте агентам для программирования управлять Hex"),
    ("Install all", "Установить все"),
    ("Update all", "Обновить все"),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Control with an agent", "Vezérlés ügynökkel"),
    ("Install CLI & skill", "CLI és készség telepítése"),
    ("Install CLI", "CLI telepítése"),
    ("Install skill", "Készség telepítése"),
    ("Update skill", "Készség frissítése"),
    ("Manage…", "Kezelés…"),
    ("Ready · 1 agent", "Kész · 1 ügynök"),
    ("Ready · {} agents", "Kész · {} ügynök"),
    ("CLI ready", "A CLI kész"),
    ("Teach me about Hex and help me configure it", "Mutasd be a Hexet, és segíts beállítani"),
    ("Copies agent instructions with anoma.ly/hex/skill.md", "Ügynöknek szóló utasításokat másol az anoma.ly/hex/skill.md címmel"),
    ("Find misheard words in my history and add them to Vocabulary", "Keresd meg a félrehallott szavakat az előzményeimben, és add hozzá őket a Szókincshez"),
    ("Summarize my last meeting", "Foglald össze a legutóbbi megbeszélésemet"),
    ("Copies a prompt for your agent", "Promptot másol az ügynöke számára"),
    ("Agent setup", "Ügynökök beállítása"),
    ("Hex skill", "Hex-készség"),
    ("MCP for Claude Desktop & Cursor", "MCP a Claude Desktophoz és a Cursorhoz"),
    ("Read-only meetings for apps without a shell", "Csak olvasható megbeszélések a parancssor nélküli alkalmazásoknak"),
    ("Let your coding agents control Hex", "Engedje, hogy kódoló ügynökei vezéreljék a Hexet"),
    ("Install all", "Összes telepítése"),
    ("Update all", "Összes frissítése"),
];

/// Turkish, for the strings above.
#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Control with an agent", "Bir ajanla kontrol edin"),
    ("Install CLI & skill", "CLI ve beceriyi yükle"),
    ("Install CLI", "CLI'yi yükle"),
    ("Install skill", "Beceriyi yükle"),
    ("Update skill", "Beceriyi güncelle"),
    ("Manage…", "Yönet…"),
    ("Ready · 1 agent", "Hazır · 1 ajan"),
    ("Ready · {} agents", "Hazır · {} ajan"),
    ("CLI ready", "CLI hazır"),
    ("Teach me about Hex and help me configure it", "Bana Hex'i anlat ve yapılandırmama yardım et"),
    ("Copies agent instructions with anoma.ly/hex/skill.md", "anoma.ly/hex/skill.md içeren ajan talimatlarını kopyalar"),
    ("Find misheard words in my history and add them to Vocabulary", "Geçmişimde yanlış duyulan kelimeleri bul ve Kelime listesine ekle"),
    ("Summarize my last meeting", "Son toplantımı özetle"),
    ("Copies a prompt for your agent", "Ajanınız için bir istem kopyalar"),
    ("Agent setup", "Ajan kurulumu"),
    ("Hex skill", "Hex becerisi"),
    ("MCP for Claude Desktop & Cursor", "Claude Desktop ve Cursor için MCP"),
    ("Read-only meetings for apps without a shell", "Kabuğu olmayan uygulamalar için salt okunur toplantılar"),
    ("Let your coding agents control Hex", "Kodlama ajanlarınızın Hex'i kontrol etmesine izin verin"),
    ("Install all", "Tümünü yükle"),
    ("Update all", "Tümünü güncelle"),
];
