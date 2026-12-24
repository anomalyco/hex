//! Models.dev-powered Custom API provider picker strings.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Provider", ["Dostawca", "服务商", "プロバイダー", "Anbieter", "Proveedor", "Провайдер"]),
    ("Choose a provider", ["Wybierz dostawcę", "选择服务商", "プロバイダーを選択", "Anbieter auswählen", "Elige un proveedor", "Виберіть провайдера"]),
    ("Search providers", ["Szukaj dostawców", "搜索服务商", "プロバイダーを検索", "Anbieter suchen", "Buscar proveedores", "Пошук провайдерів"]),
    ("Custom provider", ["Własny dostawca", "自定义服务商", "カスタムプロバイダー", "Eigener Anbieter", "Proveedor personalizado", "Власний провайдер"]),
    ("Popular", ["Popularne", "常用", "人気", "Beliebt", "Populares", "Популярні"]),
    ("All providers", ["Wszyscy dostawcy", "全部服务商", "すべてのプロバイダー", "Alle Anbieter", "Todos los proveedores", "Усі провайдери"]),
    ("Custom base URL", ["Niestandardowy Base URL", "自定义 Base URL", "カスタム Base URL", "Benutzerdefinierte Base URL", "URL base personalizada", "Власна Base URL"]),
    ("Enter API key", ["Wpisz klucz API", "输入 API 密钥", "API キーを入力", "API-Schlüssel eingeben", "Introduce la clave de API", "Введіть ключ API"]),
    ("Enter model ID", ["Wpisz ID modelu", "输入模型 ID", "モデル ID を入力", "Modell-ID eingeben", "Introduce el ID del modelo", "Введіть ID моделі"]),
    ("Use \"{model}\"", ["Użyj „{model}”", "使用“{model}”", "「{model}」を使う", "„{model}“ verwenden", "Usar «{model}»", "Використати «{model}»"]),
    ("No providers match", ["Brak pasujących dostawców", "没有匹配的服务商", "一致するプロバイダーがありません", "Keine passenden Anbieter", "No hay proveedores que coincidan", "Немає відповідних провайдерів"]),
    ("Chat", ["Czat", "对话", "チャット", "Chat", "Chat", "Чат"]),
    ("Deepgram sends audio directly and does not accept a JSON body", ["Deepgram wysyła audio bezpośrednio i nie przyjmuje treści JSON", "Deepgram 直接发送音频，不支持 JSON 请求体", "Deepgram は音声を直接送信するため、JSON ボディは使用できません", "Deepgram sendet Audio direkt und akzeptiert keinen JSON-Body", "Deepgram envía el audio directamente y no admite cuerpo JSON", "Deepgram надсилає аудіо безпосередньо і не приймає тіло JSON"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Provider", "Fournisseur"),
    ("Choose a provider", "Choisir un fournisseur"),
    ("Search providers", "Rechercher des fournisseurs"),
    ("Custom provider", "Fournisseur personnalisé"),
    ("Popular", "Populaires"),
    ("All providers", "Tous les fournisseurs"),
    ("Custom base URL", "Base URL personnalisée"),
    ("Enter API key", "Saisir la clé API"),
    ("Enter model ID", "Saisir l’ID du modèle"),
    ("Use \"{model}\"", "Utiliser « {model} »"),
    ("No providers match", "Aucun fournisseur ne correspond"),
    ("Chat", "Chat"),
    ("Deepgram sends audio directly and does not accept a JSON body", "Deepgram envoie l’audio directement et n’accepte pas de corps JSON"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Provider", "Provedor"),
    ("Choose a provider", "Escolher um provedor"),
    ("Search providers", "Buscar provedores"),
    ("Custom provider", "Provedor personalizado"),
    ("Popular", "Populares"),
    ("All providers", "Todos os provedores"),
    ("Custom base URL", "Base URL personalizada"),
    ("Enter API key", "Inserir chave de API"),
    ("Enter model ID", "Inserir ID do modelo"),
    ("Use \"{model}\"", "Usar \"{model}\""),
    ("No providers match", "Nenhum provedor corresponde"),
    ("Chat", "Chat"),
    ("Deepgram sends audio directly and does not accept a JSON body", "A Deepgram envia o áudio diretamente e não aceita corpo JSON"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Provider", "Провайдер"),
    ("Choose a provider", "Выберите провайдера"),
    ("Search providers", "Поиск провайдеров"),
    ("Custom provider", "Свой провайдер"),
    ("Popular", "Популярные"),
    ("All providers", "Все провайдеры"),
    ("Custom base URL", "Пользовательский Base URL"),
    ("Enter API key", "Введите ключ API"),
    ("Enter model ID", "Введите ID модели"),
    ("Use \"{model}\"", "Использовать «{model}»"),
    ("No providers match", "Нет подходящих провайдеров"),
    ("Chat", "Чат"),
    ("Deepgram sends audio directly and does not accept a JSON body", "Deepgram отправляет аудио напрямую и не принимает тело JSON"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Provider", "Szolgáltató"),
    ("Choose a provider", "Válasszon szolgáltatót"),
    ("Search providers", "Szolgáltatók keresése"),
    ("Custom provider", "Egyéni szolgáltató"),
    ("Popular", "Népszerű"),
    ("All providers", "Összes szolgáltató"),
    ("Custom base URL", "Egyéni Base URL"),
    ("Enter API key", "Adja meg az API-kulcsot"),
    ("Enter model ID", "Adja meg a modellazonosítót"),
    ("Use \"{model}\"", "{model} használata"),
    ("No providers match", "Nincs egyező szolgáltató"),
    ("Chat", "Csevegés"),
    ("Deepgram sends audio directly and does not accept a JSON body", "A Deepgram közvetlenül küldi az audiót, és nem fogad el JSON törzset"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Provider", "Sağlayıcı"),
    ("Choose a provider", "Sağlayıcı seçin"),
    ("Search providers", "Sağlayıcı ara"),
    ("Custom provider", "Özel sağlayıcı"),
    ("Popular", "Popüler"),
    ("All providers", "Tüm sağlayıcılar"),
    ("Custom base URL", "Özel Base URL"),
    ("Enter API key", "API anahtarı girin"),
    ("Enter model ID", "Model kimliği girin"),
    ("Use \"{model}\"", "{model} kullan"),
    ("No providers match", "Eşleşen sağlayıcı yok"),
    ("Chat", "Sohbet"),
    ("Deepgram sends audio directly and does not accept a JSON body", "Deepgram sesi doğrudan gönderir ve JSON gövdesi kabul etmez"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Provider", "Provider"),
    ("Choose a provider", "Scegli un provider"),
    ("Search providers", "Cerca provider"),
    ("Custom provider", "Provider personalizzato"),
    ("Popular", "Popolari"),
    ("All providers", "Tutti i provider"),
    ("Custom base URL", "Base URL personalizzata"),
    ("Enter API key", "Inserisci chiave API"),
    ("Enter model ID", "Inserisci ID modello"),
    ("Use \"{model}\"", "Usa \"{model}\""),
    ("No providers match", "Nessun provider corrisponde"),
    ("Chat", "Chat"),
    ("Deepgram sends audio directly and does not accept a JSON body", "Deepgram invia l'audio direttamente e non accetta un body JSON"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Provider", "Provider"),
    ("Choose a provider", "Kies een provider"),
    ("Search providers", "Providers zoeken"),
    ("Custom provider", "Aangepaste provider"),
    ("Popular", "Populair"),
    ("All providers", "Alle providers"),
    ("Custom base URL", "Aangepaste Base URL"),
    ("Enter API key", "Voer API-sleutel in"),
    ("Enter model ID", "Voer model-ID in"),
    ("Use \"{model}\"", "Gebruik \"{model}\""),
    ("No providers match", "Geen overeenkomende providers"),
    ("Chat", "Chat"),
    ("Deepgram sends audio directly and does not accept a JSON body", "Deepgram verstuurt audio rechtstreeks en accepteert geen JSON-body"),
];
