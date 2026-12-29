INSERT INTO dictation_history (id, created_at, duration_ms, target_app_name, model, language, raw_text, final_text, inserted, audio_path, transcribed_at, versions_json, kind, pinned, transcribe_ms, refine_ms) VALUES
  ('00000001-0000-4000-8000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-3 days'), 9000, 'Obsidian', 'whisper-1', 'pt',
    'é então a data continua dia quinze de janeiro falta só o time de lançamento aprovar o texto e e eu mando a versão final amanhã',
    'A data continua dia 15 de janeiro. Falta só o time de lançamento aprovar o texto, e eu mando a versão final amanhã.',
    1, '00000001-0000-4000-8000-000000000000.wav', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hours'),
    json_array(
      json_object('raw_text', 'a data continua dia quinze de janeiro falta o time aprovar o texto', 'final_text', 'A data continua dia 15 de janeiro. Falta o time aprovar o texto.', 'model', 'nova-3', 'language', 'pt', 'created_at', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 hours')),
      json_object('raw_text', 'a data continua dia cinco de janeiro falta só o time de lançamento', 'final_text', 'A data continua dia 5 de janeiro. Falta só o time de lançamento.', 'model', 'parakeet', 'language', 'pt', 'created_at', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-3 days'))),
    'dictation', 1, 640, 910),
  ('00000002-0000-4000-8000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 minutes'), 6000, 'Slack', 'whisper-1', 'pt', '', '', 0, '00000002-0000-4000-8000-000000000000.wav', NULL, '[]', 'dictation', 0, NULL, NULL),
  ('00000003-0000-4000-8000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 minutes'), 4000, 'Slack', 'whisper-1', 'pt', '', '', 0, '00000003-0000-4000-8000-000000000000.wav', NULL, '[]', 'cancelled', 0, NULL, NULL),
  ('d4', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-3 minutes'), 5200, 'Slack', 'whisper-1', 'pt', 'oi lia consegue olhar a proposta hoje', 'Oi, Lia! Consegue olhar a proposta hoje?', 1, NULL, NULL, '[]', 'dictation', 0, 480, 700),
  ('d5', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 days'), 21000, 'Visual Studio Code', 'whisper-1', 'pt', 'quando a pessoa fecha a janela durante a gravação a gente precisa guardar o áudio antes de sair porque hoje ele se perde', 'Quando a pessoa fecha a janela durante a gravação, precisamos guardar o áudio antes de sair, porque hoje ele se perde.', 1, NULL, NULL, '[]', 'dictation', 0, 900, 1200),
  ('d6', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-9 days'), 3000, NULL, 'nova-3', 'en', 'call the plumber on monday', 'Call the plumber on Monday.', 0, NULL, NULL, '[]', 'raw', 0, 300, NULL);
INSERT INTO item_folders (item_type, item_id, folder_path) VALUES ('dictation', '00000001-0000-4000-8000-000000000000', 'Trabalho/Aurora'), ('dictation', 'd5', 'Casa');
