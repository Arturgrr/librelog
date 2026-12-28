INSERT INTO folders (id, path) VALUES
  ('f1', 'Trabalho'), ('f2', 'Trabalho/Aurora'), ('f3', 'Trabalho/Aurora/Design'),
  ('f4', 'Trabalho/Contratações'), ('f5', 'Casa');

INSERT INTO sessions (id, title, folder_path, owner_user_id, created_at) VALUES
  ('s1', 'Planejamento da Aurora', 'Trabalho/Aurora', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-5 minutes')),
  ('s2', 'Conversa com a Lia', 'Trabalho/Contratações', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day')),
  ('5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33', 'Revisão do protótipo', 'Trabalho/Aurora/Design', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-3 days')),
  ('s4', 'Reforma da cozinha', 'Casa', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-9 days')),
  ('s5', '', '', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-40 days'));

INSERT INTO sessions (id, title, owner_user_id, created_at, deleted_at) VALUES
  ('s6', 'Rascunho do convite', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-6 days'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day')),
  ('s7', '', '00000000-0000-0000-0000-000000000000', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-40 days'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-28 days'));
UPDATE sessions SET trashed_at = deleted_at;

UPDATE sessions SET locked = 1 WHERE id = 's4';

INSERT INTO session_extra_folders (session_id, folder_path) VALUES ('s2', 'Trabalho/Aurora');

INSERT INTO session_documents (id, session_id, kind, title, body, sort_order) VALUES
  ('s1', 's1', 'note', '', '{"type":"doc","content":[
    {"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"Antes da reunião"}]},
    {"type":"paragraph","content":[{"type":"text","text":"Confirmar a data com o "},{"type":"text","marks":[{"type":"bold"}],"text":"time de lançamento"},{"type":"text","text":" e revisar o "},{"type":"text","marks":[{"type":"link","attrs":{"href":"https://example.com"}}],"text":"cronograma"},{"type":"text","text":"."}]},
    {"type":"bulletList","content":[
      {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"Orçamento do trimestre"}]}]},
      {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"Quem aprova o texto final"}]}]}
    ]},
    {"type":"taskList","content":[
      {"type":"taskItem","attrs":{"status":"done","checked":true},"content":[{"type":"paragraph","content":[{"type":"text","text":"Enviar o convite"}]}]},
      {"type":"taskItem","attrs":{"status":"todo","checked":false},"content":[{"type":"paragraph","content":[{"type":"text","text":"Separar as telas"}]}]}
    ]}
  ]}', 0),
  ('d1', 's1', 'summary', 'Summary', '{"type":"doc","content":[
    {"type":"heading","attrs":{"level":1},"content":[{"type":"text","text":"Decisões"}]},
    {"type":"bulletList","content":[
      {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"O lançamento fica para "},{"type":"text","marks":[{"type":"bold"}],"text":"15 de janeiro"},{"type":"text","text":", com um grupo menor na primeira semana."}]},
        {"type":"bulletList","content":[{"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"Cinquenta pessoas, escolhidas pela equipe de suporte."}]}]}]}]},
      {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"A tela inicial passa a abrir nas tarefas."}]}]}
    ]},
    {"type":"heading","attrs":{"level":2},"content":[{"type":"text","text":"Próximos passos"}]},
    {"type":"orderedList","attrs":{"start":1},"content":[
      {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"Fechar o texto do anúncio."}]}]},
      {"type":"listItem","content":[{"type":"paragraph","content":[{"type":"text","text":"Rodar "},{"type":"text","marks":[{"type":"code"}],"text":"aurora check"},{"type":"text","text":" antes de publicar."}]}]}
    ]},
    {"type":"blockquote","content":[{"type":"paragraph","content":[{"type":"text","text":"Melhor sair pequeno e certo do que grande e atrasado."}]}]}
  ]}', 1);

INSERT INTO action_items (id, session_id, source_type, text, due_at, status, assignee_human_id, assignee_name, source_order) VALUES
  ('t1', 's1', 'meeting_summary', 'Fechar o texto do anúncio', date('now', '-2 days'), 'todo', '00000000-0000-0000-0000-000000000000', '', 0),
  ('t2', 's1', 'meeting_summary', 'Escolher as cinquenta pessoas do primeiro grupo', date('now', 'localtime'), 'todo', '', 'Rafa', 1),
  ('t3', '5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33', 'meeting_summary', 'Trocar o ícone da busca', date('now', '+6 days'), 'todo', '00000000-0000-0000-0000-000000000000', '', 0),
  ('t4', '', 'user', 'Pagar o encanador', '', 'todo', '00000000-0000-0000-0000-000000000000', '', 0),
  ('t5', 's2', 'meeting_summary', 'Mandar a proposta', date('now', '-1 day'), 'done', '00000000-0000-0000-0000-000000000000', '', 0);

INSERT INTO item_folders (item_type, item_id, folder_path) VALUES ('task', 't4', 'Casa');

INSERT INTO organizations (id, name, owner_user_id, created_at, pinned, pin_order) VALUES
  ('o1', 'Estúdio Aurora', '00000000-0000-0000-0000-000000000000', '2026-01-01T00:00:00Z', 0, NULL),
  ('o2', 'Reformas Lima', '00000000-0000-0000-0000-000000000000', '2026-01-02T00:00:00Z', 0, NULL);

INSERT INTO humans (id, name, email, phone, job_title, linkedin_username, memo, organization_id, owner_user_id, created_at, pinned, pin_order, metadata_json) VALUES
  ('h1', 'Rafa Lima', 'rafa@aurora.example', '+55 11 5555-0101', 'Design', 'rafalima', 'Prefere conversar de manhã.', 'o1', '00000000-0000-0000-0000-000000000000', '2026-01-01T00:00:00Z', 1, 1,
    '{"additionalEmails":["rafa@casa.example"],"contactSummary":{"facts":["Cuida do lançamento da Aurora.","Escolhe o primeiro grupo de pessoas.","Espera o texto final do anúncio."]}}'),
  ('h2', 'Lia Moura', 'lia@aurora.example', '', 'Contratações', '', '', 'o1', '00000000-0000-0000-0000-000000000000', '2026-01-02T00:00:00Z', 0, NULL, '{}'),
  ('h3', 'Beto Lima', 'beto@reformas.example', '', '', '', '', 'o2', '00000000-0000-0000-0000-000000000000', '2026-01-03T00:00:00Z', 0, NULL, '{}'),
  ('h4', '', 'rafa@casa.example', '', '', '', '', '', '00000000-0000-0000-0000-000000000000', '2026-01-04T00:00:00Z', 0, NULL, '{}');

INSERT INTO session_participants (id, session_id, human_id, source) VALUES
  ('p1', 's1', 'h1', 'manual'), ('p2', '5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33', 'h1', 'manual'), ('p3', 's2', 'h2', 'manual');

INSERT INTO templates (id, title, description, pinned, pin_order, icon_json, targets_json, sections_json) VALUES
  ('m1', 'Reunião de lançamento', 'Para o que muda antes de publicar.', 1, 1, '{"type":"icon","value":"rocket","color":"#6b6b6b"}', '["Produto","Design"]',
    '[{"title":"Decisões","description":"O que ficou decidido, uma linha para cada."},{"title":"Pendências","description":"O que falta, com quem faz e até quando."},{"title":"Riscos","description":""}]'),
  ('m2', 'Entrevista', 'Para conhecer alguém.', 1, 2, '{"type":"emoji","value":"🎉"}', NULL, '[]');

INSERT INTO item_folders (item_type, item_id, folder_path) VALUES ('template', 'm1', 'Casa');

INSERT INTO session_documents (id, session_id, kind, title, body, sort_order) VALUES
  ('5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33', '5b0c1a52-3f0e-4a52-9d0e-0d5b8b0f9a33', 'note', '', '{"type":"doc","content":[
    {"type":"paragraph","content":[{"type":"text","text":"A tela que a equipe escolheu:"}]},
    {"type":"image","attrs":{"attachmentId":"tela.png","editorWidth":80}},
    {"type":"paragraph","content":[{"type":"text","text":"Os números ficam na planilha."}]},
    {"type":"fileAttachment","attrs":{"attachmentId":"Orçamento.xlsx","name":"Orçamento.xlsx","mimeType":"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet","size":48230}},
    {"type":"fileAttachment","attrs":{"attachmentId":"sumiu.pdf","name":"Contrato assinado.pdf","mimeType":"application/pdf","size":2411724}},
    {"type":"paragraph"}
  ]}', 0);
