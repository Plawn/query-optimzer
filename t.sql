 SELECT DISTINCT
On (
                                f.id) f.id                                                                                                           as feedback_id,
                raw_f.date                                                                                                                           AS raw_date,
                raw_f.content                                                                                                                        AS raw_content,
                jsonb_agg(DISTINCT jsonb_build_object('id', filter.id, 'name', filter.name, 'tags', jsonb_build_object('id', t.id, 'name', t.name))) AS filters,
                jsonb_agg(DISTINCT jsonb_build_object('id', i.id, 'name', i.long_description, 'type', i.insight_type_id))                            AS insights
FROM            processed_feedback f
JOIN            feedback raw_f
ON              f.feedback_id = raw_f.id
JOIN            insight i
ON              i.feedback_id = f.id
JOIN            tag_feedback_link tfl
ON              tfl.feedback_id = f.id
JOIN            tag t
ON              t.id = tfl.tag_id
JOIN            filter filter
ON              filter.id = t.filter_id
WHERE           f.project_id = 1401
AND             raw_f.date >= '2000-01-01'::date
AND             raw_f.date <= '2030-01-01'::date
GROUP BY        f.id,
                raw_f.content,
                raw_f.date
ORDER BY        f.id
LIMIT           100 